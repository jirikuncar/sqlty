use std::collections::BTreeSet;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use sqlparser::ast::{
    AlterColumnOperation, AlterTable, AlterTableOperation, AlterType, AlterTypeOperation,
    ArrayElemTypeDef, DataType, DropBehavior, Ident, ObjectName, ObjectNamePart, ObjectType,
    RenameTableNameKind, Statement,
};

use super::casts::{self, Cast};
use super::columns::RawColumn;
use super::names::{fold, parts};
use super::read::{begin, read_ops};
use super::state::{u32_range, Loader, Op, OpKind, RawForeignKey, Rel, Taint, TypeDef};
use super::view_writes::ViewKind;
use crate::analyzer::{view_columns, SqlDialect};
use crate::ddl;

pub(crate) struct History {
    loader: Loader,
    path: Arc<Vec<String>>,
    now: usize,
    since: usize,
    typed_since: u32,
    casts_known: bool,
}

struct Target<'a> {
    key: &'a str,
    column: Option<&'a str>,
    gone: &'a BTreeSet<String>,
}

const MOST_COUNTED: usize = 100;

struct Blockers {
    first: Blocker,
    others: usize,
}

enum Blocker {
    ForeignKey { name: Option<String>, owner: String },
    View { kind: &'static str, name: String },
}

impl<'a> Target<'a> {
    fn column(key: &'a str, column: &'a str) -> Self {
        static NONE: BTreeSet<String> = BTreeSet::new();
        Target {
            key,
            column: Some(column),
            gone: &NONE,
        }
    }
}

impl History {
    pub(crate) fn new() -> Self {
        let mut loader = begin("", SqlDialect::POSTGRES, Arc::default(), view_columns).loader;
        loader.dependents = Some(Box::default());
        History {
            loader,
            path: Arc::new(vec!["public".to_string()]),
            now: 0,
            since: 0,
            typed_since: 0,
            casts_known: true,
        }
    }

    pub(crate) fn replay(&mut self, sql: &str) {
        self.loader.allowance += sql.len() / 2;
        for stmt in ddl::statements(sql, false) {
            self.run(&stmt);
        }
    }

    pub(crate) fn run(&mut self, stmt: &ddl::Statement) -> Vec<String> {
        self.now += 1;
        if self.loader.exhausted() {
            return Vec::new();
        }
        self.note_unread(stmt);
        let (ops, _, path) = read_ops(stmt, SqlDialect::POSTGRES);
        if let Some(path) = path {
            self.path = Arc::new(path);
        }
        let mut refused = Vec::new();
        for kind in ops.into_iter().flat_map(actions) {
            let op = Op {
                path: Arc::clone(&self.path),
                kind,
                size: stmt.size(),
                at: self.now..self.now + 1,
            };
            refused.extend(self.refusals(&op.kind));
            self.prepare(&op.kind);
            if !self.loader.apply(&op, false) && matches!(op.kind, OpKind::View(..)) {
                self.loader.apply(&op, true);
            }
            self.index(&op.kind);
        }
        refused
    }

    pub(crate) fn column_type(&self, table: &ObjectName, column: &Ident) -> Option<&DataType> {
        Some(&self.column(table, column)?.ty)
    }

    fn column(&self, table: &ObjectName, column: &Ident) -> Option<&RawColumn> {
        let name = parts(table, self.loader.dialect);
        let (_, table) = self.loader.table_of(&name, &self.path)?;
        let name = fold(column, self.loader.dialect);
        table.columns.iter().find(|c| c.name == name)
    }

    fn note_unread(&mut self, stmt: &ddl::Statement) {
        let tokens = stmt.tokens();
        let mut words = tokens.iter().take(2).map(|token| token.to_lowercase());
        match (words.next().as_deref(), words.next().as_deref()) {
            (Some("do" | "call"), _) => {
                self.since = self.now;
                self.typed_since = u32_range(&(self.now..self.now)).start;
            }
            (Some("alter"), _) => self.note_alter(stmt),
            (Some("create"), Some("cast")) => self.casts_known = false,
            (Some("drop"), Some("table" | "view" | "materialized")) => {}
            (Some("drop"), _) if stmt.has_word("cascade") => self.since = self.now,
            _ => {}
        }
    }

    fn note_alter(&mut self, stmt: &ddl::Statement) {
        let (kind, name, action) = stmt.target_and_action("alter").unwrap_or_default();
        let mut words = action.iter().map(String::as_str);
        match (kind.as_str(), words.next(), words.next()) {
            ("view", Some("set"), Some("schema")) => {
                self.loader.taint(Taint::Relation, &name, &self.path);
            }
            ("table", Some("attach"), _) => {
                self.attach(&name, &stmt.name_parts_after("partition"));
            }
            _ => {}
        }
    }

    fn attach(&mut self, parent: &[String], partition: &[String]) {
        let parent = self.loader.table_key(parent, &self.path);
        let partition = self.loader.table_key(partition, &self.path);
        if let Some((parent, partition)) = parent.zip(partition) {
            self.loader.inherited.insert(parent.clone());
            self.loader
                .change_table(partition, |table| table.parents.push(parent));
        }
    }

    fn table(&self, name: &ObjectName) -> Option<String> {
        self.loader
            .table_key(&parts(name, self.loader.dialect), &self.path)
    }

    fn relation(&self, name: &ObjectName) -> Option<String> {
        let name = parts(name, self.loader.dialect);
        self.loader
            .lookup(&self.loader.relations, &name, &self.path)
    }

    fn prepare(&mut self, op: &OpKind) {
        match op {
            OpKind::Drop(stmt) => {
                let Statement::Drop {
                    object_type: ObjectType::Table,
                    names,
                    cascade,
                    ..
                } = &**stmt
                else {
                    return;
                };
                let keys: Vec<String> = names.iter().filter_map(|name| self.table(name)).collect();
                for key in keys {
                    if *cascade {
                        self.loader.drop_referrers(&key, |_| true);
                    }
                    self.drop_children(&key);
                }
            }
            OpKind::AlterTable(alter) => {
                if let [AlterTableOperation::DropConstraint {
                    name,
                    drop_behavior: Some(DropBehavior::Cascade),
                    ..
                }] = alter.operations.as_slice()
                {
                    self.drop_key(&alter.name, name);
                }
            }
            OpKind::AlterType(AlterType {
                name,
                operation: AlterTypeOperation::Rename(rename),
            }) => self.rename_type(name, &rename.new_name),
            _ => {}
        }
    }

    fn drop_children(&mut self, parent: &str) {
        for child in self.loader.descendants(parent) {
            self.loader.drop_referrers(&child, |_| true);
            self.loader.drop_relation(child, true);
        }
    }

    fn drop_key(&mut self, table: &ObjectName, constraint: &Ident) {
        let constraint = fold(constraint, self.loader.dialect);
        let name = parts(table, self.loader.dialect);
        let Some((key, table)) = self.loader.table_of(&name, &self.path) else {
            return;
        };
        let mut unique = table.unique.iter();
        let columns = unique
            .find(|unique| unique.name.as_ref() == Some(&constraint))
            .map(|unique| unique.columns.clone());
        let foreign = table.foreign_keys.iter().map(|fk| &fk.name);
        if foreign.flatten().any(|name| *name == constraint) {
            return;
        }
        let mut primary = table.columns.iter().filter(|column| column.primary_key);
        let groups = primary.any(|column| {
            let named = |columns: &Vec<String>| columns.contains(&column.name);
            columns.as_ref().is_none_or(named)
        });
        if groups {
            let dependents = self.loader.dependents.get_or_insert_default();
            for view in dependents.all_readers(&key, None) {
                dependents.forget(&view);
            }
        }
        self.loader.drop_referrers(&key, |referred| {
            columns.as_ref().is_none_or(|columns| {
                columns.len() == referred.len() && columns.iter().all(|c| referred.contains(c))
            })
        });
    }

    fn rename_type(&mut self, name: &ObjectName, new: &Ident) {
        let name = parts(name, self.loader.dialect);
        let Some(old) = self.loader.lookup(&self.loader.types, &name, &self.path) else {
            return;
        };
        let schema = old.split_once('.').map_or("public", |(schema, _)| schema);
        let renamed = format!("{schema}.{}", fold(new, self.loader.dialect));
        let dependents = self.loader.dependents.get_or_insert_default();
        let tables = dependents.typed.remove(&old).unwrap_or_default();
        dependents.typed.insert(renamed, tables.clone());
        for key in tables {
            let columns = self.columns(&key);
            let renamed: Vec<bool> = columns
                .map(|column| self.type_key(&column.ty).as_ref() == Some(&old))
                .collect();
            self.loader.change_table(key, |table| {
                let columns = table.columns.iter_mut().zip(renamed);
                for (column, _) in columns.filter(|(_, renamed)| *renamed) {
                    rename_in(&mut column.ty, new);
                }
            });
        }
    }

    fn columns(&self, key: &str) -> impl Iterator<Item = &RawColumn> {
        let table = self.loader.relations.get(key).and_then(Rel::table);
        table.into_iter().flat_map(|table| &table.columns)
    }

    fn type_key(&self, ty: &DataType) -> Option<String> {
        let DataType::Custom(name, _) = element(ty).1 else {
            return None;
        };
        let name = parts(name, self.loader.dialect);
        self.loader.lookup(&self.loader.types, &name, &self.path)
    }

    fn index(&mut self, op: &OpKind) {
        let mut declared = self.now;
        let (table, columns) = match op {
            OpKind::Table(create, _) => (self.table(&create.name), None),
            OpKind::AlterTable(alter) => match alter.operations.as_slice() {
                [AlterTableOperation::RenameTable { table_name }] => {
                    let (RenameTableNameKind::As(to) | RenameTableNameKind::To(to)) = table_name;
                    declared = 0;
                    (self.renamed(&alter.name, to), None)
                }
                [AlterTableOperation::AddColumn { column_def, .. }] => {
                    (self.table(&alter.name), Some(&column_def.name))
                }
                [AlterTableOperation::AlterColumn { column_name, .. }] => {
                    (self.table(&alter.name), Some(column_name))
                }
                [AlterTableOperation::AddConstraint { .. }] => {
                    self.index_foreign_keys(self.table(&alter.name), self.now);
                    return;
                }
                _ => return,
            },
            _ => return,
        };
        self.index_foreign_keys(table.clone(), declared);
        self.index_types(table, columns);
    }

    fn renamed(&self, from: &ObjectName, to: &ObjectName) -> Option<String> {
        let mut name = from.clone();
        name.0.pop();
        name.0.extend(to.0.last().cloned());
        self.table(&name)
    }

    fn index_foreign_keys(&mut self, table: Option<String>, declared: usize) {
        let Some(owner) = table else { return };
        let mut referenced = Vec::new();
        let bare = bare(&owner).to_string();
        self.loader.change_table(owner.clone(), |table| {
            let named = table.foreign_keys.iter().filter_map(|fk| fk.name.clone());
            let mut taken: FxHashSet<String> = named.collect();
            let new = table.foreign_keys.iter_mut();
            for fk in new.filter(|fk| fk.declared >= declared) {
                referenced.push(fk.key.table.clone());
                let default = format!("{bare}_{}_fkey", fk.key.columns.join("_"));
                if fk.name.is_none() && default.len() < 64 && taken.insert(default.clone()) {
                    fk.name = Some(default);
                }
            }
        });
        let dependents = self.loader.dependents.get_or_insert_default();
        for table in referenced {
            let referrers = dependents.referrers.entry(table).or_default();
            referrers.insert(owner.clone());
        }
    }

    fn index_types(&mut self, table: Option<String>, column: Option<&Ident>) {
        let Some(key) = table else { return };
        let only = column.map(|column| fold(column, self.loader.dialect));
        let columns = self
            .columns(&key)
            .filter(|column| only.as_ref().is_none_or(|only| *only == column.name));
        let types: Vec<String> = columns
            .filter_map(|column| self.type_key(&column.ty))
            .collect();
        let dependents = self.loader.dependents.get_or_insert_default();
        for ty in types {
            let tables = dependents.typed.entry(ty).or_default();
            tables.insert(key.clone());
        }
    }

    fn refusals(&self, op: &OpKind) -> Vec<String> {
        match op {
            OpKind::Drop(stmt) => self.refused_drop(stmt),
            OpKind::AlterTable(alter) => {
                let actions = alter.operations.iter();
                actions
                    .flat_map(|op| self.refused_action(&alter.name, op))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn refused_drop(&self, stmt: &Statement) -> Vec<String> {
        let Statement::Drop {
            object_type: ObjectType::Table | ObjectType::View | ObjectType::MaterializedView,
            names,
            cascade: false,
            ..
        } = stmt
        else {
            return Vec::new();
        };
        let keys: Vec<String> = names
            .iter()
            .filter_map(|name| self.relation(name))
            .collect();
        let children = keys.iter().flat_map(|key| self.loader.descendants(key));
        let gone = keys.iter().cloned().chain(children).collect();
        keys.iter()
            .filter_map(|key| {
                let blockers = self.blockers(&Target {
                    key,
                    column: None,
                    gone: &gone,
                })?;
                Some(refused_drop(&format!("`{}`", shown(key)), &blockers))
            })
            .collect()
    }

    fn refused_action(&self, table: &ObjectName, op: &AlterTableOperation) -> Vec<String> {
        let Some(key) = self.table(table) else {
            return Vec::new();
        };
        match op {
            AlterTableOperation::DropColumn {
                column_names,
                drop_behavior: None | Some(DropBehavior::Restrict),
                ..
            } => column_names
                .iter()
                .filter_map(|column| {
                    let name = fold(column, self.loader.dialect);
                    let blockers = self.blockers(&Target::column(&key, &name))?;
                    let what = format!("`{name}` of `{}`", shown(&key));
                    Some(refused_drop(&what, &blockers))
                })
                .collect(),
            AlterTableOperation::AlterColumn { column_name, op } => {
                self.refused_change(table, &key, column_name, op)
            }
            _ => Vec::new(),
        }
    }

    fn refused_change(
        &self,
        table: &ObjectName,
        key: &str,
        column: &Ident,
        op: &AlterColumnOperation,
    ) -> Vec<String> {
        let AlterColumnOperation::SetDataType {
            data_type, using, ..
        } = op
        else {
            return Vec::new();
        };
        let name = fold(column, self.loader.dialect);
        let what = format!("`{name}` of `{}`", shown(key));
        let views = self.views(&Target::column(key, &name));
        let viewed = blockers(Vec::new(), views).map(|blockers| refused_type(&what, &blockers));
        let old = self.column(table, column);
        let cast = old
            .filter(|old| using.is_none() && old.at.start >= self.typed_since)
            .and_then(|old| {
                let fix = self.missing_cast(&old.ty, data_type, column)?;
                let default = match old.has_default {
                    true => " and drop the column's default first",
                    false => "",
                };
                Some(format!(
                    "PostgreSQL refuses to change {what} from {} to {data_type}: {fix}{default}",
                    old.ty
                ))
            });
        viewed.into_iter().chain(cast).collect()
    }

    fn missing_cast(&self, old: &DataType, new: &DataType, column: &Ident) -> Option<String> {
        if !self.casts_known {
            return None;
        }
        let cast = casts::between(&self.cast_type(old)?, &self.cast_type(new)?);
        let using = |through: &str| {
            format!("no cast does it automatically; add `USING {column}{through}::{new}`")
        };
        match cast {
            Cast::Automatic => None,
            Cast::Explicit => Some(using("")),
            Cast::ThroughText => Some(using("::TEXT")),
            Cast::Missing => {
                Some("no cast does it; add a `USING` expression that converts it".to_string())
            }
        }
    }

    fn cast_type(&self, ty: &DataType) -> Option<casts::Type> {
        let (array, element) = element(ty);
        let scalar = match self.type_key(element) {
            Some(key) => match self.loader.types.get(&key)? {
                TypeDef::Enum(_) => casts::Scalar::Enum(key),
                _ => return None,
            },
            None => casts::builtin(element)?,
        };
        Some(casts::Type { array, scalar })
    }

    fn blockers(&self, target: &Target) -> Option<Blockers> {
        let mut keys = self.foreign_keys(target);
        keys.sort_by_key(|(at, _)| *at);
        blockers(keys, self.views(target))
    }

    fn foreign_keys(&self, target: &Target) -> Vec<(usize, Blocker)> {
        let &Target { key, column, gone } = target;
        let dependents = self.loader.dependents.iter();
        let owners = dependents
            .filter_map(|dependents| dependents.referrers.get(key))
            .flatten();
        let blocks = |owner: &str, fk: &RawForeignKey| {
            let referred = match column {
                None => owner != key,
                Some(column) => {
                    let leaves =
                        owner == key && fk.key.columns.iter().any(|own| own.as_str() == column);
                    fk.key.referred.iter().any(|name| name == column) && !leaves
                }
            };
            referred && fk.key.table == key && fk.declared >= self.since
        };
        owners
            .filter(|owner| !gone.contains(*owner))
            .take(MOST_COUNTED)
            .filter_map(|owner| Some((owner, self.loader.relations.get(owner)?.table()?)))
            .flat_map(|(owner, table)| table.foreign_keys.iter().map(move |fk| (owner, fk)))
            .filter(|(owner, fk)| blocks(owner, fk))
            .map(|(owner, fk)| {
                let blocker = Blocker::ForeignKey {
                    name: fk.name.clone(),
                    owner: shown(owner).to_string(),
                };
                (fk.declared, blocker)
            })
            .collect()
    }

    fn views(&self, target: &Target) -> Option<(Blocker, usize)> {
        let &Target { key, column, gone } = target;
        let dependents = self.loader.dependents.as_deref()?;
        let created = |view: &str| {
            let defined = self.loader.defined.get(view)?;
            Some(defined.at.start).filter(|at| *at >= self.since)
        };
        let direct = dependents
            .readers(key, column)
            .filter(|view| !gone.contains(*view))
            .take(MOST_COUNTED)
            .filter(|view| created(view).is_some());
        let first = direct.min_by_key(|view| created(view))?;
        let every = dependents.some_readers(key, column, MOST_COUNTED);
        let known = every
            .iter()
            .filter(|view| created(view).is_some() && !gone.contains(*view));
        let kind = match self.loader.views.get(first) {
            Some(ViewKind::Materialized) => "materialized view",
            _ => "view",
        };
        let first = Blocker::View {
            kind,
            name: shown(first).to_string(),
        };
        Some((first, known.count()))
    }
}

fn blockers(keys: Vec<(usize, Blocker)>, views: Option<(Blocker, usize)>) -> Option<Blockers> {
    let (view, readers) = views.unzip();
    let count = keys.len() + readers.unwrap_or_default();
    let first = keys.into_iter().map(|(_, key)| key).next().or(view)?;
    Some(Blockers {
        first,
        others: count.saturating_sub(1),
    })
}

fn refused_drop(what: &str, blockers: &Blockers) -> String {
    let fix = match (&blockers.first, blockers.others) {
        (Blocker::ForeignKey { .. }, 0) => {
            "drop the foreign key first, or add `CASCADE` to drop it too"
        }
        (Blocker::View { kind: "view", .. }, 0) => {
            "drop or replace the view first, or add `CASCADE` to drop it too"
        }
        (Blocker::View { .. }, 0) => "drop the view first, or add `CASCADE` to drop it too",
        _ => "drop them first, or add `CASCADE` to drop them too",
    };
    format!(
        "PostgreSQL refuses to drop {what}: {}; {fix}",
        reason(blockers)
    )
}

fn refused_type(what: &str, blockers: &Blockers) -> String {
    let fix = match blockers.others {
        0 => "drop the view first and create it again after",
        _ => "drop them first and create them again after",
    };
    format!(
        "PostgreSQL refuses to change the type of {what}: {}; {fix}",
        reason(blockers)
    )
}

fn reason(blockers: &Blockers) -> String {
    let first = match &blockers.first {
        Blocker::ForeignKey {
            name: Some(name),
            owner,
        } => format!("foreign key `{name}` of `{owner}` references it"),
        Blocker::ForeignKey { name: None, owner } => {
            format!("a foreign key of `{owner}` references it")
        }
        Blocker::View { kind, name } => format!("{kind} `{name}` reads it"),
    };
    match blockers.others {
        0 => first,
        1 => format!("{first}, and 1 more object depends on it"),
        others if others + 1 >= MOST_COUNTED => {
            format!("{first}, and many more objects depend on it")
        }
        others => format!("{first}, and {others} more objects depend on it"),
    }
}

fn actions(op: OpKind) -> Vec<OpKind> {
    match op {
        OpKind::AlterTable(mut alter) => {
            let mut operations = std::mem::take(&mut alter.operations);
            operations.sort_by_key(pass);
            let single = |op| {
                OpKind::AlterTable(Box::new(AlterTable {
                    operations: vec![op],
                    ..(*alter).clone()
                }))
            };
            operations.into_iter().map(single).collect()
        }
        op => vec![op],
    }
}

fn pass(op: &AlterTableOperation) -> usize {
    match op {
        AlterTableOperation::DropColumn { .. } | AlterTableOperation::DropConstraint { .. } => 0,
        _ => 1,
    }
}

fn element(ty: &DataType) -> (bool, &DataType) {
    match ty {
        DataType::Array(
            ArrayElemTypeDef::SquareBracket(inner, _) | ArrayElemTypeDef::Qualified(inner, _),
        ) => (true, element(inner).1),
        ty => (false, ty),
    }
}

fn rename_in(ty: &mut DataType, new: &Ident) {
    if let DataType::Array(
        ArrayElemTypeDef::SquareBracket(inner, _) | ArrayElemTypeDef::Qualified(inner, _),
    ) = ty
    {
        return rename_in(inner, new);
    }
    let DataType::Custom(old, _) = ty else { return };
    old.0.pop();
    old.0.push(ObjectNamePart::Identifier(new.clone()));
}

fn bare(key: &str) -> &str {
    key.split_once('.').map_or(key, |(_, name)| name)
}

fn shown(key: &str) -> &str {
    key.strip_prefix("public.").unwrap_or(key)
}
