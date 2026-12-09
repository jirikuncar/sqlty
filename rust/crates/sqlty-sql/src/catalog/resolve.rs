use std::ops::ControlFlow;
use std::sync::{Arc, OnceLock};

use rustc_hash::FxHashMap;

use sqlparser::ast::{visit_expressions, ArrayElemTypeDef, DataType, EnumMember, Expr, Ident};

use crate::analyzer::{canonical_type, extension_bit, typed, SqlDialect};
use crate::ddl::RowEvents;
use crate::values::{self, Value};

use super::columns::{narrowed, Checks, RawColumn};
use super::names::{lookup_key, type_key};
use super::state::{
    primary_key, u32_range, Loader, RawFunction, RawReturn, RawTable, Rel, TypeDef,
};
use super::{
    Catalog, CatalogData, Comments, Extensions, Function, FunctionReturn, Index, IndexMethod,
    NameIndex, Relation, SchemaColumn, Source, TableRelation, TypeOverrides, UserType,
    BUILTIN_SCHEMAS,
};

type Keyed<T> = FxHashMap<Arc<str>, T>;

type Composite<'a> = (&'a str, &'a [(String, DataType)]);

#[cfg(test)]
thread_local! {
    pub(super) static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static FUNCTIONS_RESOLVED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Loader {
    pub(super) fn sources(&self, catalog: &Catalog) -> FxHashMap<Arc<str>, Source> {
        let mut found = FxHashMap::default();
        let defined = self.defined.iter().filter_map(|(key, defined)| {
            let (shared, _) = catalog.relations.get_key_value(key.as_str())?;
            Some((shared, defined, self.relations.get(key)?))
        });
        for (shared, defined, rel) in defined {
            let described = defined.comments.as_deref();
            let (columns, mut comments): (Box<[_]>, Vec<_>) = match rel {
                Rel::Table(table) => (
                    table.columns.iter().map(|c| c.at.clone()).collect(),
                    (0u32..)
                        .zip(&table.columns)
                        .filter_map(|(at, c)| Some((at, c.comment()?.into())))
                        .collect(),
                ),
                Rel::View(columns) => (
                    Box::default(),
                    (described.iter().flat_map(|d| &d.view_columns))
                        .filter_map(|(name, text)| {
                            let at = columns.iter().position(|c| c.name == *name)?;
                            Some((u32::try_from(at).ok()?, text.clone()))
                        })
                        .collect(),
                ),
            };
            comments.sort_unstable_by_key(|(at, _)| *at);
            let comments = Comments {
                relation: described.and_then(|d| d.relation.clone()),
                columns: comments.into(),
            };
            let source = Source::new(u32_range(&defined.at), columns, comments);
            found.insert(Arc::clone(shared), source);
        }
        found
    }

    pub(super) fn snapshot(&mut self) -> &Catalog {
        self.resolve_stale_relations();
        if !self.stale_functions.is_empty() {
            self.rebuild_functions();
        }
        let catalog = self.cache.take().unwrap_or_else(|| self.build());
        self.cache.insert(catalog)
    }

    pub(super) fn build(&self) -> Catalog {
        #[cfg(test)]
        BUILDS.with(|count| count.set(count.get() + 1));
        let dialect = self.dialect;
        let path = self.search_path.clone();
        let user_types = self.user_types(&path);
        let resolver = Resolver {
            types: &user_types,
            path: &path,
            dialect,
            overrides: &self.overrides,
        };
        let mut relations = FxHashMap::default();
        let mut user_relations = 0;
        for (key, rel) in &self.relations {
            if !BUILTIN_SCHEMAS
                .iter()
                .any(|s| key.starts_with(&format!("{s}.")))
            {
                user_relations += 1;
            }
            relations.insert(Arc::from(key.as_str()), resolver.relation(key, rel));
        }
        let mut composites: FxHashMap<String, Vec<SchemaColumn>> = self
            .types
            .iter()
            .filter_map(|(key, def)| match def {
                TypeDef::Composite(fields) => Some((
                    key.clone(),
                    fields
                        .iter()
                        .map(|(name, ty)| {
                            let not_null = resolver.not_null(ty);
                            resolver.column(name, name, ty, not_null, false, Checks::default())
                        })
                        .collect(),
                )),
                _ => None,
            })
            .collect();
        for (old, new) in &self.type_aliases {
            if let Some(fields) = composites.get(new).cloned() {
                composites.entry(old.clone()).or_insert(fields);
            }
        }
        let (functions, unknown_functions) = self.build_functions(&resolver, &relations);
        let data = CatalogData {
            relations,
            types: user_types,
            composites,
            functions,
            unknown_functions,
            type_names: self
                .types
                .keys()
                .chain(self.type_aliases.keys())
                .map(|key| (Arc::from(key.as_str()), ()))
                .collect(),
            search_path: path,
            extensions: Extensions(
                self.extensions
                    .keys()
                    .fold(0, |mask, name| mask | extension_bit(name)),
            ),
            extension_schemas: {
                let mut schemas: Vec<String> = self.extensions.values().cloned().collect();
                schemas.sort_unstable();
                schemas.dedup();
                schemas
            },
            user_relations,
            postgres: self.postgres,
            overrides: Arc::clone(&self.overrides),
            index: NameIndex::default(),
            tenants: OnceLock::new(),
            sources: FxHashMap::default(),
        };
        Catalog {
            data: Arc::new(data),
            databases: None,
        }
    }

    pub(super) fn build_functions(
        &self,
        resolver: &Resolver<'_>,
        relations: &FxHashMap<Arc<str>, Relation>,
    ) -> (Keyed<Vec<Function>>, Keyed<()>) {
        let functions = self
            .functions
            .iter()
            .filter(|(key, _)| !self.unknown_functions.contains(*key))
            .map(|(key, overloads)| {
                (
                    Arc::from(key.as_str()),
                    function(overloads, resolver, relations),
                )
            })
            .collect();
        let unknown = self
            .unknown_functions
            .iter()
            .map(|key| (Arc::from(key.as_str()), ()))
            .collect();
        (functions, unknown)
    }

    fn resolve_stale_relations(&mut self) {
        let stale = std::mem::take(&mut self.stale_relations);
        if let Some(cache) = self.cache.as_mut() {
            let resolver = cache.resolver(self.dialect);
            let resolved: Vec<_> = stale
                .into_iter()
                .map(|key| {
                    let relation = self
                        .relations
                        .get(&key)
                        .map(|rel| resolver.relation(&key, rel));
                    (key, relation)
                })
                .collect();
            for (key, relation) in resolved {
                let user = !BUILTIN_SCHEMAS
                    .iter()
                    .any(|schema| key.starts_with(&format!("{schema}.")));
                match relation {
                    Some(relation) => {
                        if cache.relations.insert(Arc::from(key), relation).is_none() && user {
                            cache.user_relations += 1;
                        }
                    }
                    None => {
                        if cache.relations.remove(key.as_str()).is_some() && user {
                            cache.user_relations -= 1;
                        }
                    }
                }
            }
        }
    }

    fn rebuild_functions(&mut self) {
        let stale = std::mem::take(&mut self.stale_functions);
        let Some(mut cache) = self.cache.take() else {
            return;
        };
        let resolver = cache.resolver(self.dialect);
        let mut built = Vec::with_capacity(stale.len());
        for key in stale {
            let overloads = self
                .functions
                .get(&key)
                .filter(|_| !self.unknown_functions.contains(&key))
                .map(|overloads| function(overloads, &resolver, &cache.relations));
            built.push((key, overloads));
        }
        for (key, overloads) in built {
            cache.unknown_functions.remove(key.as_str());
            match overloads {
                Some(overloads) => {
                    cache.functions.insert(Arc::from(key), overloads);
                }
                None => {
                    cache.functions.remove(key.as_str());
                    if self.unknown_functions.contains(&key) {
                        cache.unknown_functions.insert(Arc::from(key), ());
                    }
                }
            }
        }
        self.cache = Some(cache);
    }

    fn user_types(&self, path: &[String]) -> FxHashMap<String, UserType> {
        let mut user_types = self.user_types_with(path, &FxHashMap::default());
        self.composite_rows(path, &mut user_types);
        user_types
    }

    fn composite_rows(&self, path: &[String], user_types: &mut FxHashMap<String, UserType>) {
        let behind: FxHashMap<&str, Composite<'_>> = (self.types.keys())
            .chain(self.type_aliases.keys())
            .filter_map(|key| Some((key.as_str(), self.composite_behind(key, path)?)))
            .collect();
        let mut dependents: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
        for (&key, &(composite, _)) in &behind {
            dependents.entry(composite).or_default().push(key);
        }
        for keys in dependents.values_mut() {
            keys.sort_unstable_by_key(|key| !self.types.contains_key(*key));
        }
        let mut rows = FxHashMap::default();
        let mut cyclic: FxHashMap<&str, Option<bool>> = FxHashMap::default();
        for (root, def) in &self.types {
            let TypeDef::Composite(fields) = def else {
                continue;
            };
            if cyclic.contains_key(root.as_str()) {
                continue;
            }
            cyclic.insert(root, None);
            let mut stack = vec![(root.as_str(), fields.as_slice(), 0, false)];
            while let Some((key, fields, next, on_cycle)) = stack.last_mut() {
                if let Some((_, ty)) = fields.get(*next) {
                    *next += 1;
                    let field = self
                        .field_type_key(ty, path, user_types)
                        .filter(|found| {
                            user_types.get(*found).is_none_or(|user| {
                                self.overrides.for_type(&user.sql_type).is_none()
                            })
                        })
                        .and_then(|found| behind.get(found).copied());
                    match field.map(|field| (field, cyclic.get(field.0))) {
                        Some((_, Some(None))) => *on_cycle = true,
                        Some((_, Some(Some(field_on_cycle)))) => *on_cycle |= field_on_cycle,
                        Some(((field, fields), None)) => {
                            cyclic.insert(field, None);
                            stack.push((field, fields, 0, false));
                        }
                        None => {}
                    }
                    continue;
                }
                let (key, fields, on_cycle) = (*key, *fields, *on_cycle);
                stack.pop();
                if let Some((.., parent)) = stack.last_mut() {
                    *parent |= on_cycle;
                }
                cyclic.insert(key, Some(on_cycle));
                let row = (!on_cycle)
                    .then(|| self.resolver(path, user_types).row(fields))
                    .flatten();
                rows.insert(key.to_string(), row);
                for &dependent in dependents.get(key).into_iter().flatten() {
                    let user = match self.type_aliases.get(dependent) {
                        Some(new) if !self.types.contains_key(dependent) => {
                            user_types.get(new).cloned()
                        }
                        _ => self.resolve_user_type(dependent, path, 0, &rows),
                    };
                    user_types.extend(user.map(|user| (dependent.to_string(), user)));
                }
            }
        }
    }

    fn user_types_with(
        &self,
        path: &[String],
        composites: &FxHashMap<String, Option<String>>,
    ) -> FxHashMap<String, UserType> {
        let mut user_types: FxHashMap<String, UserType> = self
            .types
            .keys()
            .filter_map(|key| {
                Some((
                    key.clone(),
                    self.resolve_user_type(key, path, 0, composites)?,
                ))
            })
            .collect();
        for (old, new) in &self.type_aliases {
            if let Some(user) = user_types.get(new).cloned() {
                user_types.entry(old.clone()).or_insert(user);
            }
        }
        user_types
    }

    fn resolver<'a>(
        &'a self,
        path: &'a [String],
        types: &'a FxHashMap<String, UserType>,
    ) -> Resolver<'a> {
        Resolver {
            types,
            path,
            dialect: self.dialect,
            overrides: &self.overrides,
        }
    }

    fn field_type_key<'a>(
        &self,
        ty: &DataType,
        path: &[String],
        user_types: &'a FxHashMap<String, UserType>,
    ) -> Option<&'a str> {
        match ty {
            DataType::Array(
                ArrayElemTypeDef::AngleBracket(inner)
                | ArrayElemTypeDef::Parenthesis(inner)
                | ArrayElemTypeDef::Qualified(inner, _)
                | ArrayElemTypeDef::SquareBracket(inner, _),
            ) => self.field_type_key(inner, path, user_types),
            _ => lookup_key(user_types, path, &type_key(ty, self.dialect)?),
        }
    }

    fn composite_behind<'a>(&'a self, key: &'a str, path: &[String]) -> Option<Composite<'a>> {
        let mut key = match self.type_aliases.get(key) {
            Some(new) if !self.types.contains_key(key) => new.as_str(),
            _ => key,
        };
        for _ in 0..=16 {
            match self.types.get(key)? {
                TypeDef::Composite(fields) => return Some((key, fields)),
                TypeDef::Domain(base, ..) => {
                    key = lookup_key(&self.types, path, &type_key(base, self.dialect)?)?;
                }
                _ => return None,
            }
        }
        None
    }

    pub(super) fn resolve_user_type(
        &self,
        key: &str,
        path: &[String],
        depth: usize,
        composites: &FxHashMap<String, Option<String>>,
    ) -> Option<UserType> {
        let short = key.rsplit('.').next().unwrap_or(key).to_uppercase();
        Some(match self.types.get(key)? {
            TypeDef::Enum(labels) => UserType {
                sql_type: short,
                python_type: (!labels.is_empty()).then(|| literal_of(labels)),
                allowed_values: Some(labels.as_slice().into()),
                values: (!labels.is_empty())
                    .then(|| labels.iter().cloned().map(Value::Str).collect()),
                not_null: false,
            },
            TypeDef::Composite(_) => UserType {
                sql_type: short,
                python_type: composites.get(key).cloned().flatten(),
                allowed_values: None,
                values: None,
                not_null: false,
            },
            TypeDef::Unknown => UserType {
                sql_type: short,
                python_type: None,
                allowed_values: None,
                values: None,
                not_null: false,
            },
            TypeDef::Domain(base, own, not_null) => {
                let inner = type_key(base, self.dialect)
                    .filter(|_| depth < 16)
                    .and_then(|name| lookup_key(&self.types, path, &name))
                    .and_then(|inner| self.resolve_user_type(inner, path, depth + 1, composites));
                let mut user = inner.unwrap_or_else(|| UserType {
                    sql_type: canonical_type(base, self.dialect),
                    python_type: None,
                    allowed_values: None,
                    values: None,
                    not_null: false,
                });
                user.not_null |= *not_null;
                user.python_type = narrowed(user.python_type, &user.sql_type, own.as_deref());
                user.values = literal_values(user.python_type.as_deref());
                user
            }
        })
    }
}

impl Catalog {
    fn resolver(&self, dialect: SqlDialect) -> Resolver<'_> {
        Resolver {
            types: &self.types,
            path: &self.search_path,
            dialect,
            overrides: &self.overrides,
        }
    }

    pub(crate) fn resolve_type(
        &self,
        dt: &DataType,
        dialect: SqlDialect,
    ) -> (String, Option<String>, Option<Arc<[Value]>>) {
        let resolved = self.resolver(dialect).resolve(dt);
        (resolved.sql_type, resolved.python_type, resolved.values)
    }
}

pub(super) struct Resolver<'a> {
    pub(super) types: &'a FxHashMap<String, UserType>,
    pub(super) path: &'a [String],
    pub(super) dialect: SqlDialect,
    pub(super) overrides: &'a TypeOverrides,
}

pub(super) struct Resolved<'a> {
    pub(super) sql_type: String,
    pub(super) python_type: Option<String>,
    pub(super) allowed_values: Option<&'a Arc<[String]>>,
    pub(super) values: Option<Arc<[Value]>>,
}

impl<'a> Resolver<'a> {
    pub(super) fn user_type(&self, name: &str) -> Option<&'a UserType> {
        let types = self.types;
        lookup_key(types, self.path, name).and_then(|key| types.get(key))
    }

    fn row(&self, fields: &[(String, DataType)]) -> Option<String> {
        let fields: Option<Vec<String>> = fields
            .iter()
            .map(|(_, ty)| {
                let not_null = self.not_null(ty);
                let field = self.resolve(ty);
                field
                    .python_type
                    .or_else(|| typed(field.sql_type, None, self.dialect).0)
                    .map(|python| {
                        if not_null {
                            python
                        } else {
                            format!("{python} | None")
                        }
                    })
            })
            .collect();
        fields
            .filter(|fields| !fields.is_empty())
            .map(|fields| format!("tuple[{}]", fields.join(", ")))
    }

    pub(super) fn not_null(&self, dt: &DataType) -> bool {
        type_key(dt, self.dialect)
            .and_then(|name| self.user_type(&name))
            .is_some_and(|user| user.not_null)
    }

    pub(super) fn resolve(&self, dt: &DataType) -> Resolved<'a> {
        let mut resolved = self.resolve_declared(dt);
        if matches!(dt, DataType::Array(element) if *element != ArrayElemTypeDef::None) {
            return resolved;
        }
        if let Some(python) = self.overrides.for_type(&resolved.sql_type) {
            resolved.python_type = Some(python.to_string());
            resolved.allowed_values = None;
            resolved.values = None;
        }
        resolved
    }

    fn resolve_declared(&self, dt: &DataType) -> Resolved<'a> {
        let dialect = self.dialect;
        if let DataType::Array(
            ArrayElemTypeDef::AngleBracket(inner)
            | ArrayElemTypeDef::Parenthesis(inner)
            | ArrayElemTypeDef::Qualified(inner, _)
            | ArrayElemTypeDef::SquareBracket(inner, _),
        ) = dt
        {
            let Resolved {
                sql_type: sql,
                python_type: python,
                ..
            } = self.resolve(inner);
            let size = match dt {
                DataType::Array(
                    ArrayElemTypeDef::SquareBracket(_, Some(size))
                    | ArrayElemTypeDef::Qualified(_, Some(size)),
                ) => format!("[{size}]"),
                _ => String::new(),
            };
            let python = python.or_else(|| typed(sql.clone(), None, dialect).0);
            let fixed = !size.is_empty() && dialect == SqlDialect::Other("duckdb");
            let python_type = match self.overrides.for_type("ARRAY") {
                Some("list") => Some(format!(
                    "list[{}]",
                    python.as_deref().unwrap_or("typing.Any")
                )),
                Some(converted) => Some(converted.to_string()),
                None if dialect == SqlDialect::Sqlite => Some("str".to_string()),
                None if fixed => python.map(|ty| format!("tuple[{ty}, ...]")),
                None => python.map(|ty| format!("list[{ty}]")),
            };
            return Resolved {
                sql_type: format!("ARRAY<{sql}>{size}"),
                python_type,
                allowed_values: None,
                values: None,
            };
        }
        if let (DataType::Enum(members, _), false) = (dt, dialect == SqlDialect::Postgres) {
            let labels: Vec<String> = members
                .iter()
                .map(|member| match member {
                    EnumMember::Name(name) | EnumMember::NamedValue(name, _) => name.clone(),
                })
                .collect();
            return Resolved {
                sql_type: canonical_type(dt, dialect),
                python_type: (!labels.is_empty()).then(|| literal_of(&labels)),
                allowed_values: None,
                values: (!labels.is_empty()).then(|| labels.into_iter().map(Value::Str).collect()),
            };
        }
        match type_key(dt, dialect).and_then(|name| self.user_type(&name)) {
            Some(found) => Resolved {
                sql_type: found.sql_type.clone(),
                python_type: found.python_type.clone(),
                allowed_values: found.allowed_values.as_ref(),
                values: found.values.clone(),
            },
            None => Resolved {
                sql_type: canonical_type(dt, dialect),
                python_type: None,
                allowed_values: None,
                values: None,
            },
        }
    }

    pub(super) fn column(
        &self,
        name: &str,
        ident: &str,
        ty: &DataType,
        not_null: bool,
        has_default: bool,
        checked: Checks<'_>,
    ) -> SchemaColumn {
        let resolved = self.resolve(ty);
        let overridden = resolved.python_type.is_some();
        let python_type = checked.apply(
            resolved.python_type,
            &resolved.sql_type,
            resolved.allowed_values.is_some(),
        );
        let values = literal_values(python_type.as_deref());
        let checked = checked
            .padded(&resolved.sql_type)
            .filter(|_| values.is_none() && !overridden)
            .map(Arc::from);
        SchemaColumn {
            name: name.to_string(),
            ident: ident.to_string(),
            sql_type: resolved.sql_type,
            values,
            checked,
            python_type,
            not_null,
            has_default,
            default: None,
            generated: None,
            primary_key: false,
            foreign_key: false,
            allowed_values: resolved.allowed_values.cloned(),
            invisible: false,
        }
    }

    pub(super) fn relation(&self, key: &str, rel: &Rel) -> Relation {
        match rel {
            Rel::Table(table) if table.unknown => Relation::Unknown,
            Rel::Table(table) => Relation::Table(Box::new(
                TableRelation {
                    columns: table
                        .columns
                        .iter()
                        .map(|c| {
                            let mut column = SchemaColumn {
                                primary_key: c.primary_key,
                                foreign_key: table
                                    .foreign_keys
                                    .iter()
                                    .any(|fk| fk.key.columns.contains(&c.name)),
                                invisible: c.invisible,
                                default: c.default.clone(),
                                generated: c
                                    .generated()
                                    .filter(|expr| !reads_generated(expr, &table.columns))
                                    .map(|expr| Box::new(expr.clone())),
                                ..self.column(
                                    &c.name,
                                    &c.ident,
                                    &c.ty,
                                    c.not_null,
                                    c.has_default,
                                    c.checks(),
                                )
                            };
                            if let Some(python) = self.overrides.for_column(key, &c.name) {
                                column.python_type = Some(python.to_string());
                                column.values = None;
                                column.checked = None;
                                column.allowed_values = None;
                            }
                            column
                        })
                        .collect(),
                    nonnull_groups: table
                        .nonnull_groups
                        .iter()
                        .filter(|group| {
                            group
                                .iter()
                                .all(|name| table.columns.iter().any(|c| c.name == *name))
                        })
                        .cloned()
                        .collect(),
                    checks: table.checks.clone(),
                    row_triggers: table.row_triggers.iter().fold(
                        RowEvents::default(),
                        |all, (_, events)| RowEvents {
                            insert: all.insert || events.insert,
                            update: all.update || events.update,
                        },
                    ),
                    foreign_keys: table
                        .foreign_keys
                        .iter()
                        .filter(|fk| fk.immediate && fk.validated)
                        .map(|fk| fk.key.clone())
                        .collect(),
                    declared_foreign_keys: table
                        .foreign_keys
                        .iter()
                        .map(|fk| fk.key.clone())
                        .collect(),
                    unique: table
                        .unique
                        .iter()
                        .filter(|key| {
                            key.columns
                                .iter()
                                .all(|name| table.columns.iter().any(|c| c.name == *name))
                        })
                        .map(|key| key.columns.clone())
                        .collect(),
                    indexes: keys(table)
                        .chain(table.indexes.iter().map(|raw| raw.index.clone()))
                        .filter(|index| {
                            index
                                .columns
                                .iter()
                                .flatten()
                                .all(|name| table.columns.iter().any(|c| c.name == *name))
                        })
                        .collect(),
                    row_security: table.row_security,
                    force_row_security: table.force_row_security,
                    row_security_at: table.row_security_at.clone(),
                    policies: table.policies.clone(),
                    by_name: Vec::new(),
                }
                .indexed(),
            )),
            Rel::View(columns) => Relation::View(columns.clone()),
        }
    }
}

fn keys(table: &RawTable) -> impl Iterator<Item = Index> + '_ {
    let primary = Some(primary_key(table)).filter(|key| !key.is_empty());
    let unique = table.unique.iter().map(|key| key.columns.clone());
    primary.into_iter().chain(unique).map(|columns| Index {
        columns: columns.into_iter().map(Some).collect(),
        reads: Vec::new(),
        method: IndexMethod::BTree,
    })
}

fn reads_generated(expr: &Expr, columns: &[RawColumn]) -> bool {
    let generated = |ident: &Ident| {
        columns
            .iter()
            .any(|c| c.generated().is_some() && c.name.eq_ignore_ascii_case(&ident.value))
    };
    visit_expressions(expr, |expr| match expr {
        Expr::Identifier(ident) if generated(ident) => ControlFlow::Break(()),
        Expr::CompoundIdentifier(parts) if parts.last().is_some_and(generated) => {
            ControlFlow::Break(())
        }
        _ => ControlFlow::Continue(()),
    })
    .is_break()
}

pub(super) fn literal_values(python: Option<&str>) -> Option<Arc<[Value]>> {
    python.and_then(values::parse).map(Arc::from)
}

pub(super) fn literal_of(labels: &[String]) -> String {
    let labels: Vec<Value> = labels.iter().cloned().map(Value::Str).collect();
    values::render(&labels).unwrap_or_default()
}

fn function(
    overloads: &[RawFunction],
    resolver: &Resolver<'_>,
    relations: &FxHashMap<Arc<str>, Relation>,
) -> Vec<Function> {
    #[cfg(test)]
    FUNCTIONS_RESOLVED.with(|count| count.set(count.get() + 1));
    let (path, dialect) = (resolver.path, resolver.dialect);
    overloads
        .iter()
        .map(|f| {
            let returns = match &f.returns {
                RawReturn::Rows(columns) => FunctionReturn::Rows(
                    columns
                        .iter()
                        .map(|(name, ty)| {
                            let not_null = resolver.not_null(ty);
                            resolver.column(name, name, ty, not_null, false, Checks::default())
                        })
                        .collect(),
                ),
                RawReturn::Scalar(ty) | RawReturn::SetOf(ty) => {
                    let set_of = matches!(f.returns, RawReturn::SetOf(_));
                    let rows = type_key(ty, dialect)
                        .and_then(|name| lookup_key(relations, path, &name).map(str::to_string))
                        .and_then(|key| match relations.get(key.as_str()) {
                            Some(Relation::Table(table)) => Some(table.columns.clone()),
                            Some(Relation::View(columns)) => {
                                Some(columns.iter().map(view_column).collect())
                            }
                            _ => None,
                        });
                    match rows {
                        Some(columns) if set_of => FunctionReturn::Rows(columns),
                        Some(columns) => {
                            let Resolved {
                                sql_type: sql,
                                python_type: python,
                                ..
                            } = resolver.resolve(ty);
                            let columns = columns
                                .into_iter()
                                .map(|column| SchemaColumn {
                                    not_null: false,
                                    ..column
                                })
                                .collect();
                            FunctionReturn::Row(typed(sql, python, dialect), columns)
                        }
                        _ => {
                            let Resolved {
                                sql_type: sql,
                                python_type: python,
                                ..
                            } = resolver.resolve(ty);
                            let value = if sql == "VOID" {
                                (Some("None".to_string()), Some(sql))
                            } else {
                                typed(sql, python, dialect)
                            };
                            if set_of {
                                FunctionReturn::SetOf(value)
                            } else {
                                FunctionReturn::Scalar(value)
                            }
                        }
                    }
                }
            };
            let fixed = f.args.len() - usize::from(f.variadic);
            Function {
                required: f.required,
                max: if f.variadic { usize::MAX } else { f.args.len() },
                args: f.args[..fixed]
                    .iter()
                    .map(|ty| {
                        let resolved = resolver.resolve(ty);
                        typed(resolved.sql_type, resolved.python_type, dialect)
                    })
                    .collect(),
                returns,
                strict: f.strict,
            }
        })
        .collect()
}

fn view_column(column: &crate::analyzer::Column) -> SchemaColumn {
    SchemaColumn {
        name: column.name.clone(),
        ident: column.name.clone(),
        sql_type: column.sql_type.clone().unwrap_or_default(),
        python_type: column.python_type.clone(),
        not_null: column.nullability == crate::analyzer::Nullability::NonNull,
        has_default: false,
        default: None,
        generated: None,
        primary_key: false,
        foreign_key: false,
        allowed_values: None,
        values: column.values.clone(),
        checked: None,
        invisible: false,
    }
}
