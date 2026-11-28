//! Resolution: raw tables, views and types into the [`Catalog`] the analyzer reads.
//!
//! `Loader::build` resolves everything; `schema_column` and `resolve_rel` resolve
//! one relation when the loader updates the cached catalog in place.

use std::ops::ControlFlow;
use std::sync::{Arc, OnceLock};

use rustc_hash::FxHashMap;

use sqlparser::ast::{visit_expressions, ArrayElemTypeDef, DataType, EnumMember, Expr, Ident};

use crate::analyzer::{canonical_type, extension_bit, typed, Extensions, SqlDialect};
use crate::ddl::RowEvents;
use crate::values::{self, Value};

use super::columns::{narrowed, Checks, RawColumn};
use super::index::NameIndex;
use super::loader::{u32_range, Loader, RawFunction, RawReturn, Rel, TypeDef};
use super::names::{lookup_key, type_key};
use super::{
    Catalog, CatalogData, Comments, Function, FunctionReturn, Relation, SchemaColumn, Source,
    TableRelation, TypeOverrides, UserType, BUILTIN_SCHEMAS,
};

/// A catalog map, by `schema.name`.
type Keyed<T> = FxHashMap<Arc<str>, T>;

#[cfg(test)]
thread_local! {
    /// How many times `Loader::build` ran on this thread; read by the timing test.
    pub(super) static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many functions were resolved on this thread.
    pub(super) static FUNCTIONS_RESOLVED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Loader {
    /// Where the schema defines each relation of `catalog` it defines itself.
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

    /// The catalog as it stands now.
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
        let mut user_types: FxHashMap<String, UserType> = self
            .types
            .keys()
            .filter_map(|key| Some((key.clone(), self.resolve_user_type(key, &path, 0)?)))
            .collect();
        for (old, new) in &self.type_aliases {
            if let Some(user) = user_types.get(new).cloned() {
                user_types.entry(old.clone()).or_insert(user);
            }
        }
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
                            resolver.column(name, name, ty, false, false, Checks::default())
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

    /// The function part of the catalog: overloads of known shape, and the keys of those
    /// of unknown shape. It reads user types (through `resolver`) and `SETOF table`
    /// functions read `relations`, so a change to either may need it again.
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

    /// Mark function `key` of the cached catalog stale; the next `snapshot` resolves it
    /// again once, however often it changed in between.
    pub(super) fn refresh_function(&mut self, key: String) {
        if self.cache.is_some() {
            self.stale_functions.insert(key);
        }
    }

    /// Resolve the stale relations of the cached catalog again, or drop them from it.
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

    /// Resolve the stale functions of the cached catalog again, leaving the rest as they are.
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

    /// The type a domain, enum or composite `key` gives its columns; domains over other
    /// types resolve through them, up to a fixed depth.
    pub(super) fn resolve_user_type(
        &self,
        key: &str,
        path: &[String],
        depth: usize,
    ) -> Option<UserType> {
        let short = key.rsplit('.').next().unwrap_or(key).to_uppercase();
        Some(match self.types.get(key)? {
            TypeDef::Enum(labels) => UserType {
                sql_type: short,
                python_type: (!labels.is_empty()).then(|| literal_of(labels)),
                allowed_values: Some(labels.as_slice().into()),
                values: (!labels.is_empty())
                    .then(|| labels.iter().cloned().map(Value::Str).collect()),
            },
            TypeDef::Composite(_) => UserType {
                sql_type: short,
                python_type: None,
                allowed_values: None,
                values: None,
            },
            TypeDef::Unknown => UserType {
                sql_type: short,
                python_type: None,
                allowed_values: None,
                values: None,
            },
            TypeDef::Domain(base, own) => {
                let inner = type_key(base, self.dialect)
                    .filter(|_| depth < 16)
                    .and_then(|name| lookup_key(&self.types, path, &name))
                    .and_then(|inner| self.resolve_user_type(inner, path, depth + 1));
                let mut user = inner.unwrap_or_else(|| UserType {
                    sql_type: canonical_type(base, self.dialect),
                    python_type: None,
                    allowed_values: None,
                    values: None,
                });
                user.python_type = narrowed(user.python_type, &user.sql_type, own.as_deref());
                user.values = literal_values(user.python_type.as_deref());
                user
            }
        })
    }
}

/// Resolves declared column types against the user types of one catalog.
///
/// `build` and the in-place update of a cached catalog share it, so a column resolves
/// the same either way.
pub(super) struct Resolver<'a> {
    pub(super) types: &'a FxHashMap<String, UserType>,
    pub(super) path: &'a [String],
    pub(super) dialect: SqlDialect,
    pub(super) overrides: &'a TypeOverrides,
}

/// A declared type as columns show it.
pub(super) struct Resolved<'a> {
    pub(super) sql_type: String,
    pub(super) python_type: Option<String>,
    /// The labels of the enum the type is.
    pub(super) allowed_values: Option<&'a Arc<[String]>>,
    /// The values of a `Literal` `python_type`.
    pub(super) values: Option<Arc<[Value]>>,
}

impl<'a> Resolver<'a> {
    /// The user type a lookup name (such as `app.percent`) finds along the search path.
    pub(super) fn user_type(&self, name: &str) -> Option<&'a UserType> {
        let types = self.types;
        lookup_key(types, self.path, name).and_then(|key| types.get(key))
    }

    /// `dt` as SQL and Python types; user types are looked up once.
    /// The type `dt` declares, with the Python type the project sets for it, if any.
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
            // DuckDB's fixed-size `ARRAY` comes back as a tuple (see `SqlType::python`).
            let fixed = !size.is_empty() && dialect == SqlDialect::Other("duckdb");
            let python_type = match self.overrides.for_type("ARRAY") {
                // A bare container is a converter that decodes the elements too.
                Some("list") => Some(format!(
                    "list[{}]",
                    python.as_deref().unwrap_or("typing.Any")
                )),
                Some(converted) => Some(converted.to_string()),
                // SQLite has no arrays: sqlite3 returns the stored text, JSON for the ORMs.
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
            // MySQL `ENUM('a', 'b')`.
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

    /// A column declared `ty`.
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
        let python_type = checked.apply(
            resolved.python_type,
            &resolved.sql_type,
            resolved.allowed_values.is_some(),
        );
        SchemaColumn {
            name: name.to_string(),
            ident: ident.to_string(),
            sql_type: resolved.sql_type,
            values: literal_values(python_type.as_deref()),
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

    /// A raw relation as the catalog holds it.
    pub(super) fn relation(&self, key: &str, rel: &Rel) -> Relation {
        match rel {
            Rel::Table(table) if table.unknown => Relation::Unknown,
            Rel::Table(table) => Relation::Table(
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
                                column.allowed_values = None;
                            }
                            column
                        })
                        .collect(),
                    // A group naming a dropped or renamed column no longer holds.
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
                    // A key naming a dropped or renamed column no longer holds.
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
                    row_security: table.row_security,
                    force_row_security: table.force_row_security,
                    row_security_at: table.row_security_at.clone(),
                    policies: table.policies.clone(),
                    by_name: Vec::new(),
                }
                .indexed(),
            ),
            Rel::View(columns) => Relation::View(columns.clone()),
        }
    }
}

/// Whether a generated column's expression reads a generated column of `columns`.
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

/// The values of a `Literal` Python type, read once when the catalog is built so the
/// analyzer gets them as data.
pub(super) fn literal_values(python: Option<&str>) -> Option<Arc<[Value]>> {
    python.and_then(values::parse).map(Arc::from)
}

/// The labels of an enum as a `typing.Literal`.
pub(super) fn literal_of(labels: &[String]) -> String {
    let labels: Vec<Value> = labels.iter().cloned().map(Value::Str).collect();
    values::render(&labels).unwrap_or_default()
}

/// The overloads of one function as the catalog holds them: user types resolve through
/// `resolver`, and a function returning a table has its rows follow `relations`.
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
                            resolver.column(name, name, ty, false, false, Checks::default())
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

/// A view's output column as a function returning the view's rows lists it.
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
        invisible: false,
    }
}
