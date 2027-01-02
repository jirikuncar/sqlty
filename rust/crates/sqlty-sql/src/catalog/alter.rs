use std::borrow::Cow;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use sqlparser::ast::{
    AlterColumnOperation, AlterTable, AlterTableOperation, AlterType, AlterTypeAddValuePosition,
    AlterTypeOperation, ColumnDef, ColumnOption, ColumnOptionDef, DataType, Expr, Ident,
    MySQLColumnPosition, ObjectName, RenameTableNameKind, TableConstraint,
};

use crate::analyzer::SqlDialect;

use super::columns::{
    add_proofs, add_values, apply_check, discriminating, mark_primary_key, nonnull_groups,
    raw_column, unique_columns, unique_key, RawColumn,
};
use super::dependents::{gone_from, lost_columns, lost_keys};
use super::losses::{lost_values, proves_less};
use super::names::{fold, parts};
use super::policies;
use super::state::{
    columns_read, name_check, AlterFail, Loader, NamedCheck, NotNullConstraint, RawTable, Rel,
    Taint, TypeDef, LARGE_ENUM,
};
use crate::ddl::NotNull;
use crate::values;

impl Loader {
    pub(super) fn alter_table(&mut self, alter: &AlterTable, path: &[String]) -> bool {
        let name = parts(&alter.name, self.dialect);
        if let [op] = alter.operations.as_slice() {
            if self.alter_in_place(op, alter.only, &name, path) {
                return true;
            }
        }
        let Some((key, root)) = self.table_of(&name, path) else {
            let Some(key) = self.lookup(&self.relations, &name, path) else {
                return alter.if_exists;
            };
            if let [AlterTableOperation::RenameTable { table_name }] = alter.operations.as_slice() {
                self.rename_relation(&key, renamed(table_name), path);
                return true;
            }
            let reshapes = alter.operations.iter().any(|op| {
                matches!(
                    op,
                    AlterTableOperation::AddColumn { .. }
                        | AlterTableOperation::DropColumn { .. }
                        | AlterTableOperation::RenameColumn { .. }
                        | AlterTableOperation::ChangeColumn { .. }
                        | AlterTableOperation::ModifyColumn { .. }
                        | AlterTableOperation::AlterColumn { .. }
                        | AlterTableOperation::RenameTable { .. }
                )
            });
            if reshapes {
                self.taint(Taint::Relation, &name, path);
            }
            return true;
        };
        let mut root = root.clone();
        let mut rename = None;
        let mut failed = None;
        let at = self.stamp();
        let bare = key.split_once('.').map_or(key.as_str(), |(_, name)| name);
        let (mut keys, mut columns) = (Vec::new(), Vec::new());
        for op in &alter.operations {
            keys.push(lost_keys(&root, bare, op, self.dialect));
            columns.extend(lost_columns(&root, op, self.dialect));
            if let Some(known) = self.change_parents(&mut root, &key, op, path) {
                match known {
                    true => continue,
                    false => return false,
                }
            }
            if let AlterTableOperation::AddConstraint {
                constraint: TableConstraint::ForeignKey(fk),
                not_valid,
            } = op
            {
                let fk = self.foreign_key(fk, &fk.columns, &key, &root, path, !not_valid);
                root.foreign_keys.push(fk);
                continue;
            }
            let added = match op {
                AlterTableOperation::AddColumn { column_def, .. } => {
                    let name = fold(&column_def.name, self.dialect);
                    (!root.columns.iter().any(|c| c.name == name)).then_some(column_def)
                }
                _ => None,
            };
            if let Err(fail) = alter_op(&mut root, &key, op, true, &mut rename, self.dialect) {
                failed = Some(fail);
                break;
            }
            if let Some(def) = added {
                for option in &def.options {
                    if let ColumnOption::ForeignKey(fk) = &option.option {
                        let columns = [def.name.clone()];
                        let fk = self.foreign_key(fk, &columns, &key, &root, path, true);
                        root.foreign_keys.push(fk);
                    }
                }
            }
        }
        if matches!(failed, Some(AlterFail::Missing)) {
            if root.unknown && alter.operations.iter().any(may_prove_less) {
                self.lose(&key);
            }
            return false;
        }
        let unsupported = failed.is_some();
        if unsupported {
            self.skipped.push(("table", alter.name.to_string()));
        }
        let row_security = |op: &AlterTableOperation| {
            matches!(
                op,
                AlterTableOperation::EnableRowLevelSecurity
                    | AlterTableOperation::DisableRowLevelSecurity
                    | AlterTableOperation::ForceRowLevelSecurity
                    | AlterTableOperation::NoForceRowLevelSecurity
            )
        };
        if alter.operations.iter().any(row_security) {
            root.row_security_at = self.at.clone();
        }
        let columns: Arc<[String]> = columns.into();
        let mut changed = vec![(key.clone(), root)];
        if !alter.only {
            let dropped = self.dropped_in_children(&key, &columns);
            let children = self.descendants(&key).into_iter().filter_map(|child| {
                let table = self.relations.get(&child)?.table()?.clone();
                Some((child, table))
            });
            for (child, mut table) in children {
                for op in alter.operations.iter().filter(|op| !row_security(op)) {
                    let op = inherited_op(op, dropped.get(&child), self.dialect);
                    let _ = alter_op(&mut table, &child, &op, false, &mut None, self.dialect);
                }
                changed.push((child, table));
            }
        }
        let renames =
            |op: &AlterTableOperation| matches!(op, AlterTableOperation::RenameColumn { .. });
        let renames = alter.operations.iter().any(renames);
        let unnamed = alter
            .operations
            .iter()
            .any(|op| matches!(op, AlterTableOperation::DropConstraint { .. }));
        let drops = unnamed || alter.operations.iter().any(may_prove_less);
        let mut values = Some(FxHashSet::default());
        for (name, mut table) in changed {
            if let (true, Some(Rel::Table(old))) = (name != key, self.relations.get(&name)) {
                let gone = gone_from(old, &table, &columns);
                self.lose_columns(at, &name, &gone);
            } else {
                self.lose_columns(at, &name, &columns);
            }
            for lost in keys.iter().filter(|_| name == key || table.partition) {
                self.lose_keys(at, &name, lost);
            }
            table.unknown |= unsupported;
            if renames {
                self.outdate_readers(&name);
            }
            if let (true, Some(Rel::Table(old))) = (drops, self.relations.get(&name)) {
                let old = Arc::clone(old);
                self.note_losses(&name, (&old, &table), unnamed, &mut values);
            }
            if matches!(self.relations.get(&name), Some(Rel::Table(old)) if **old == table) {
                continue;
            }
            self.set_relation(name, Some(Rel::Table(Arc::new(table))));
        }
        self.forget_view_values(values.as_ref());
        if let Some(new_name) = rename {
            self.rename_relation(&key, &new_name, path);
        }
        true
    }

    fn change_parents(
        &mut self,
        root: &mut RawTable,
        key: &str,
        op: &AlterTableOperation,
        path: &[String],
    ) -> Option<bool> {
        let (AlterTableOperation::Inherit { parent: name }
        | AlterTableOperation::NoInherit { parent: name }
        | AlterTableOperation::DetachPartitionOf {
            partition: name, ..
        }) = op
        else {
            return None;
        };
        let Some(other) = self.table_key(&parts(name, self.dialect), path) else {
            return Some(false);
        };
        match op {
            AlterTableOperation::Inherit { .. } => root.parents.push(other),
            AlterTableOperation::NoInherit { .. } => {
                self.leave_parents(key, std::slice::from_ref(&other));
                root.parents.retain(|own| *own != other);
                self.own_columns(root);
            }
            _ => {
                self.leave_parents(&other, &[key.to_string()]);
                self.change_table(other, |table| {
                    table.parents.clear();
                    table.partition = false;
                    for column in &mut table.columns {
                        column.inherited = false;
                    }
                });
            }
        }
        Some(true)
    }

    fn rename_relation(&mut self, key: &str, name: &ObjectName, path: &[String]) {
        let (schema, _) = key.split_once('.').unwrap_or(("public", ""));
        let new_key = match parts(name, self.dialect).as_slice() {
            [only] => format!("{schema}.{only}"),
            _ => self.new_key(name, path),
        };
        self.move_relation(key, &new_key);
        self.refresh_relation(key.to_string());
        self.refresh_relation(new_key);
    }

    pub(super) fn add_not_null(
        &mut self,
        name: &[String],
        not_null: &NotNull,
        path: &[String],
    ) -> bool {
        let Some(key) = self.table_key(name, path) else {
            return false;
        };
        let bare = key.split_once('.').map_or(key.as_str(), |(_, name)| name);
        let constraint = NotNullConstraint {
            name: not_null
                .name
                .clone()
                .unwrap_or_else(|| format!("{bare}_{}_not_null", not_null.column)),
            column: not_null.column.clone(),
            valid: not_null.valid,
            inherit: not_null.inherit,
        };
        let mut keys = vec![key.clone()];
        if not_null.inherit {
            keys.extend(self.descendants(&key));
        }
        for key in keys {
            let constraint = constraint.clone();
            self.change_table(key, |table| {
                let Some(column) = table
                    .columns
                    .iter_mut()
                    .find(|c| c.name == constraint.column)
                else {
                    return;
                };
                if !column.not_null {
                    column.not_null = constraint.valid;
                    table.not_null.push(constraint);
                }
            });
        }
        true
    }

    pub(super) fn note_losses(
        &mut self,
        key: &str,
        (old, new): (&RawTable, &RawTable),
        unnamed: bool,
        values: &mut Option<FxHashSet<u32>>,
    ) {
        if proves_less(old, new) {
            self.lose(key);
        }
        match values {
            Some(values) if !old.unknown => values.extend(lost_values(old, new, unnamed)),
            _ if unnamed => *values = None,
            _ => {}
        }
    }

    pub(super) fn unenforce(&mut self, name: &[String], constraint: &str, path: &[String]) -> bool {
        let Some(key) = self.table_key(name, path) else {
            return false;
        };
        let dialect = self.dialect;
        let bare = key.split_once('.').map_or(key.as_str(), |(_, name)| name);
        let mut values = Some(FxHashSet::default());
        for key in std::iter::once(key.clone()).chain(self.descendants(&key)) {
            let old = self.relations.get(&key).and_then(Rel::table).cloned();
            self.change_table(key.clone(), |table| {
                drop_check(table, constraint, dialect);
                for fk in &mut table.foreign_keys {
                    fk.immediate &= !fk.is_named(constraint, bare);
                }
            });
            let new = self.relations.get(&key).and_then(Rel::table).cloned();
            for (old, new) in old.iter().zip(&new) {
                self.note_losses(&key, (old, new), true, &mut values);
            }
        }
        self.forget_view_values(values.as_ref());
        true
    }

    fn alter_in_place(
        &mut self,
        op: &AlterTableOperation,
        only: bool,
        name: &[String],
        path: &[String],
    ) -> bool {
        let Some((key, table)) = self.table_of(name, path) else {
            return false;
        };
        if !only && self.children.contains_key(&key) {
            return false;
        }
        let has = |column: &Ident| {
            let name = fold(column, self.dialect);
            table.columns.iter().any(|c| c.name == name)
        };
        let mut fk = None;
        let changes = match op {
            AlterTableOperation::AddColumn {
                column_def,
                column_position,
                ..
            } => {
                let anchored = match column_position {
                    Some(MySQLColumnPosition::After(after)) => has(after),
                    _ => true,
                };
                let refers = column_def
                    .options
                    .iter()
                    .any(|option| matches!(option.option, ColumnOption::ForeignKey(_)));
                if !anchored || refers {
                    return false;
                }
                !has(&column_def.name)
            }
            AlterTableOperation::AddConstraint {
                constraint: TableConstraint::Unique(unique),
                ..
            } => {
                let name = unique.name.as_ref().or(unique.index_name.as_ref());
                unique_key(name, &unique.columns, self.dialect).is_some()
            }
            AlterTableOperation::AddConstraint {
                constraint: TableConstraint::Check(_),
                not_valid: false,
            } => true,
            AlterTableOperation::AddConstraint {
                constraint: TableConstraint::ForeignKey(constraint),
                not_valid,
            } => {
                fk = Some(self.foreign_key(
                    constraint,
                    &constraint.columns,
                    &key,
                    table,
                    path,
                    !not_valid,
                ));
                true
            }
            _ => return false,
        };
        if changes {
            let dialect = self.dialect;
            let at = key.clone();
            let resolved = (self.stale_relations.get(&key)).copied();
            let resolved = resolved.unwrap_or(table.columns.len());
            self.change_table(key, |table| {
                let _ = alter_op(table, &at, op, true, &mut None, dialect);
                table.foreign_keys.extend(fk);
            });
            if let Some(stale) = (self.stale_relations.get_mut(&at)).filter(|_| only_appends(op)) {
                *stale = resolved;
            }
        }
        true
    }

    pub(super) fn alter_composite(&mut self, alter: &AlterTable, path: &[String]) -> bool {
        let dialect = self.dialect;
        let Some(key) = self.lookup(&self.types, &parts(&alter.name, self.dialect), path) else {
            return false;
        };
        let def = (self.types.entry(key.clone())).or_insert(TypeDef::Unknown);
        let applied = match def {
            TypeDef::Composite(fields) => alter
                .operations
                .iter()
                .all(|op| alter_field(fields, op, dialect)),
            _ => false,
        };
        if !applied {
            *def = TypeDef::Unknown;
            self.skipped
                .push(("type", parts(&alter.name, dialect).join(".")));
        }
        self.refresh_type(&key);
        true
    }

    pub(super) fn alter_type(&mut self, alter: &AlterType, path: &[String]) -> bool {
        let Some(key) = self.lookup(&self.types, &parts(&alter.name, self.dialect), path) else {
            return false;
        };
        let def = (self.types.entry(key.clone())).or_insert(TypeDef::Unknown);
        if !matches!(alter.operation, AlterTypeOperation::AddValue(_)) {
            self.enum_labels.remove(&key);
        }
        match (&alter.operation, def) {
            (AlterTypeOperation::AddValue(add), TypeDef::Enum(labels)) => {
                let value = add.value.value.clone();
                let new = if labels.len() > LARGE_ENUM {
                    self.enum_labels
                        .entry(key.clone())
                        .or_insert_with(|| labels.iter().cloned().collect())
                        .insert(value.clone())
                } else {
                    !labels.contains(&value)
                };
                if new {
                    let at = add.position.as_ref().and_then(|position| {
                        let (anchor, after) = match position {
                            AlterTypeAddValuePosition::Before(anchor) => (anchor, 0),
                            AlterTypeAddValuePosition::After(anchor) => (anchor, 1),
                        };
                        labels
                            .iter()
                            .position(|label| *label == anchor.value)
                            .map(|at| at + after)
                    });
                    labels.insert(at.unwrap_or(labels.len()), value);
                }
            }
            (AlterTypeOperation::RenameValue(rename), TypeDef::Enum(labels)) => {
                match labels.iter_mut().find(|label| **label == rename.from.value) {
                    Some(label) => label.clone_from(&rename.to.value),
                    None => return false,
                }
            }
            (AlterTypeOperation::Rename(rename), def) => {
                let def = std::mem::replace(def, TypeDef::Unknown);
                let schema = key.split_once('.').map_or("public", |(schema, _)| schema);
                let new_key = format!("{schema}.{}", fold(&rename.new_name, self.dialect));
                self.types.remove(&key);
                for target in self.type_aliases.values_mut() {
                    if *target == key {
                        target.clone_from(&new_key);
                    }
                }
                self.type_aliases.remove(&new_key);
                self.type_aliases.insert(key.clone(), new_key.clone());
                self.types.insert(new_key, def);
                self.cache = None;
            }
            (_, def) => {
                *def = TypeDef::Unknown;
                self.skipped.push(("type", alter.name.to_string()));
            }
        }
        self.refresh_type(&key);
        true
    }
}

fn alter_field(
    fields: &mut Vec<(String, DataType)>,
    op: &AlterTableOperation,
    dialect: SqlDialect,
) -> bool {
    let field = |fields: &mut Vec<(String, DataType)>, name: &Ident| {
        let name = fold(name, dialect);
        fields.iter().position(|(field, _)| *field == name)
    };
    match op {
        AlterTableOperation::AddColumn { column_def, .. } => {
            fields.push((
                fold(&column_def.name, dialect),
                column_def.data_type.clone(),
            ));
            true
        }
        AlterTableOperation::DropColumn {
            column_names,
            if_exists,
            ..
        } => column_names.iter().all(|name| match field(fields, name) {
            Some(at) => {
                fields.remove(at);
                true
            }
            None => *if_exists,
        }),
        AlterTableOperation::AlterColumn {
            column_name,
            op: AlterColumnOperation::SetDataType { data_type, .. },
        } => field(fields, column_name).is_some_and(|at| {
            fields[at].1 = data_type.clone();
            true
        }),
        AlterTableOperation::RenameColumn {
            old_column_name,
            new_column_name,
        } => field(fields, old_column_name).is_some_and(|at| {
            fields[at].0 = fold(new_column_name, dialect);
            true
        }),
        _ => false,
    }
}

fn renamed(name: &RenameTableNameKind) -> &ObjectName {
    let (RenameTableNameKind::As(name) | RenameTableNameKind::To(name)) = name;
    name
}

fn only_appends(op: &AlterTableOperation) -> bool {
    let AlterTableOperation::AddColumn {
        column_def,
        column_position: None,
        ..
    } = op
    else {
        return false;
    };
    (column_def.options.iter()).all(|option| {
        matches!(
            option.option,
            ColumnOption::Null | ColumnOption::NotNull | ColumnOption::Default(_)
        )
    })
}

pub(super) fn alter_op(
    table: &mut RawTable,
    key: &str,
    op: &AlterTableOperation,
    strict: bool,
    rename: &mut Option<ObjectName>,
    dialect: SqlDialect,
) -> Result<(), AlterFail> {
    let missing = || {
        if strict {
            Err(AlterFail::Missing)
        } else {
            Ok(())
        }
    };
    let position = |table: &RawTable, name: &Ident| {
        let name = fold(name, dialect);
        table.columns.iter().position(|c| c.name == name)
    };
    let place = |table: &mut RawTable, column, at: Option<&MySQLColumnPosition>| {
        let index = match at {
            None => table.columns.len(),
            Some(MySQLColumnPosition::First) => 0,
            Some(MySQLColumnPosition::After(after)) => match position(table, after) {
                Some(index) => index + 1,
                None => return missing(),
            },
        };
        table.columns.insert(index, column);
        Ok(())
    };
    let keeps_checks = matches!(
        op,
        AlterTableOperation::AddConstraint { .. }
            | AlterTableOperation::DropConstraint { .. }
            | AlterTableOperation::DropColumn { .. }
            | AlterTableOperation::DropIndex { .. }
            | AlterTableOperation::DropForeignKey { .. }
            | AlterTableOperation::ValidateConstraint { .. }
            | AlterTableOperation::EnableRowLevelSecurity
            | AlterTableOperation::DisableRowLevelSecurity
            | AlterTableOperation::ForceRowLevelSecurity
            | AlterTableOperation::NoForceRowLevelSecurity
    );
    if !keeps_checks {
        forget_names(table);
    }
    match op {
        AlterTableOperation::AddColumn {
            column_def,
            column_position,
            ..
        } => {
            if position(table, &column_def.name).is_none() {
                let mut column = raw_column(column_def, dialect);
                column.inherited = !strict;
                if column.primary_key {
                    forget_primary_key(table);
                }
                table.own_checks |= column_has_own_check(column_def);
                place(table, column, column_position.as_ref())?;
                named_not_null(table, column_def, dialect);
                table.unique.extend(unique_columns(column_def, dialect));
                let bare = key.split_once('.').map_or(key, |(_, name)| name);
                for option in &column_def.options {
                    if let ColumnOption::Check(check) = &option.option {
                        name_check(table, bare, check.name.as_ref(), &check.expr, dialect);
                    }
                }
            }
        }
        AlterTableOperation::ModifyColumn {
            col_name: old_name,
            data_type,
            options,
            column_position,
        }
        | AlterTableOperation::ChangeColumn {
            old_name,
            data_type,
            options,
            column_position,
            ..
        } => {
            let Some(at) = position(table, old_name) else {
                return missing();
            };
            let name = match op {
                AlterTableOperation::ChangeColumn { new_name, .. } => new_name,
                _ => old_name,
            };
            let def = ColumnDef {
                name: name.clone(),
                data_type: data_type.clone(),
                options: options
                    .iter()
                    .map(|option| ColumnOptionDef {
                        name: None,
                        option: option.clone(),
                    })
                    .collect(),
            };
            let old = table.columns.remove(at);
            let mut column = raw_column(&def, dialect);
            rename_in_keys(table, &old.name, &column.name);
            column.primary_key |= old.primary_key;
            column.not_null |= old.primary_key;
            column.key_position = old.key_position;
            match column_position {
                None => table.columns.insert(at, column),
                Some(_) => place(table, column, column_position.as_ref())?,
            }
        }
        AlterTableOperation::DropColumn {
            column_names,
            if_exists,
            ..
        } => {
            for name in column_names {
                match position(table, name) {
                    Some(at) => {
                        let name = table.columns.remove(at).name;
                        table
                            .foreign_keys
                            .retain(|fk| !fk.key.columns.contains(&name));
                        table.not_null.retain(|c| c.column != name);
                        table.unique.retain(|key| !key.columns.contains(&name));
                        table.indexes.retain(|raw| {
                            !raw.index.holds(&name) && !raw.predicate.contains(&name)
                        });
                        drop_checks_reading(table, &name, dialect);
                        policies::drop_column(&mut table.policies, &name, dialect);
                    }
                    None if !if_exists => missing()?,
                    None => {}
                }
            }
        }
        AlterTableOperation::RenameColumn {
            old_column_name,
            new_column_name,
        } => match position(table, old_column_name) {
            Some(at) => {
                let name = fold(new_column_name, dialect);
                let old = std::mem::replace(&mut table.columns[at].name, name.clone());
                rename_in_keys(table, &old, &name);
                rename_in_checks(table, &old, &name, dialect);
                policies::rename_column(&mut table.policies, &old, &name, dialect);
                let column = &mut table.columns[at];
                column.at = 0..0;
                column.ident = match new_column_name.quote_style {
                    Some(_) => new_column_name.to_string(),
                    None if matches!(dialect, SqlDialect::Postgres(_)) => column.name.clone(),
                    None => new_column_name.value.clone(),
                };
            }
            None => missing()?,
        },
        AlterTableOperation::RenameTable { table_name } => {
            if strict {
                *rename = Some(renamed(table_name).clone());
            }
        }
        AlterTableOperation::AlterColumn { column_name, op } => {
            let Some(at) = position(table, column_name) else {
                return missing();
            };
            let name = &table.columns[at].name;
            match op {
                AlterColumnOperation::SetNotNull => {
                    for constraint in table.not_null.iter_mut().filter(|c| c.column == *name) {
                        constraint.valid = true;
                    }
                    table.columns[at].not_null = true;
                }
                AlterColumnOperation::DropNotNull => {
                    table.not_null.retain(|c| c.column != *name);
                    table.columns[at].not_null = false;
                }
                AlterColumnOperation::SetDataType { data_type, .. } => {
                    table.columns[at].ty = data_type.clone();
                    table.columns[at].values = None;
                }
                AlterColumnOperation::SetDefault { value } => {
                    table.columns[at].has_default = true;
                    table.columns[at].default = Some(Box::new(value.clone()));
                }
                AlterColumnOperation::AddGenerated { .. } => {
                    table.columns[at].has_default = true;
                }
                AlterColumnOperation::DropDefault => {
                    table.columns[at].has_default = false;
                    table.columns[at].default = None;
                    table.columns[at].set_rare(|rare| rare.generated = None);
                }
                AlterColumnOperation::GenericOptions { .. } => {}
            }
        }
        AlterTableOperation::DropPrimaryKey { .. } => {
            for column in &mut table.columns {
                column.primary_key = false;
            }
        }
        AlterTableOperation::AddConstraint {
            constraint: TableConstraint::PrimaryKey(pk),
            ..
        } => {
            forget_primary_key(table);
            for (position, index_column) in pk.columns.iter().enumerate() {
                mark_primary_key(
                    &mut table.columns,
                    &index_column.column.expr,
                    dialect,
                    position,
                );
            }
        }
        AlterTableOperation::AddConstraint {
            constraint: TableConstraint::Unique(unique),
            ..
        } => {
            let name = unique.name.as_ref().or(unique.index_name.as_ref());
            table
                .unique
                .extend(unique_key(name, &unique.columns, dialect));
        }
        AlterTableOperation::AddConstraint { constraint, .. }
            if !strict && is_own_check(constraint) => {}
        AlterTableOperation::AddConstraint {
            constraint: TableConstraint::Check(check),
            not_valid: false,
        } => {
            table.own_checks |= check.no_inherit;
            apply_check(&mut table.columns, &check.expr, dialect);
            add_proofs(table, &check.expr, dialect);
            let bare = key.split_once('.').map_or(key, |(_, name)| name);
            name_check(table, bare, check.name.as_ref(), &check.expr, dialect);
        }
        AlterTableOperation::AddConstraint {
            constraint: TableConstraint::Check(_),
            not_valid: true,
        } => forget_names(table),
        AlterTableOperation::DropConstraint { name, .. } => {
            let name = fold(name, dialect);
            drop_check(table, &name, dialect);
            drop_not_null(table, key, &name);
            drop_foreign_key(table, &name);
            drop_unique(table, &name);
        }
        AlterTableOperation::RenameConstraint { old_name, new_name } => {
            let old_name = fold(old_name, dialect);
            let not_null = table.not_null.iter_mut().map(|c| &mut c.name);
            let unique = table.unique.iter_mut().filter_map(|key| key.name.as_mut());
            let foreign = table.foreign_keys.iter_mut();
            let foreign = foreign.filter_map(|fk| fk.name.as_mut());
            let names = not_null.chain(unique).chain(foreign);
            for name in names.filter(|name| **name == old_name) {
                *name = fold(new_name, dialect);
            }
        }
        AlterTableOperation::DropIndex { name } => drop_index(table, &fold(name, dialect)),
        AlterTableOperation::DropForeignKey { name, .. } => {
            drop_foreign_key(table, &fold(name, dialect));
        }
        AlterTableOperation::ValidateConstraint { name } => {
            let name = fold(name, dialect);
            for fk in &mut table.foreign_keys {
                fk.validated |= fk.name.as_ref() == Some(&name);
            }
            for constraint in table.not_null.iter_mut().filter(|c| c.name == name) {
                constraint.valid = true;
                for column in table
                    .columns
                    .iter_mut()
                    .filter(|c| c.name == constraint.column)
                {
                    column.not_null = true;
                }
            }
        }
        AlterTableOperation::EnableRowLevelSecurity => table.row_security = true,
        AlterTableOperation::DisableRowLevelSecurity => table.row_security = false,
        AlterTableOperation::ForceRowLevelSecurity => table.force_row_security = true,
        AlterTableOperation::NoForceRowLevelSecurity => table.force_row_security = false,
        AlterTableOperation::SwapWith { .. } => return Err(AlterFail::Unsupported),
        _ => {}
    }
    Ok(())
}

fn may_prove_less(op: &AlterTableOperation) -> bool {
    matches!(
        op,
        AlterTableOperation::DropColumn { .. }
            | AlterTableOperation::DropForeignKey { .. }
            | AlterTableOperation::AlterColumn {
                op: AlterColumnOperation::DropNotNull,
                ..
            }
    )
}

fn inherited_op<'a>(
    op: &'a AlterTableOperation,
    dropped: Option<&FxHashSet<&str>>,
    dialect: SqlDialect,
) -> Cow<'a, AlterTableOperation> {
    let AlterTableOperation::DropColumn {
        has_column_keyword,
        column_names,
        if_exists,
        drop_behavior,
    } = op
    else {
        return Cow::Borrowed(op);
    };
    let goes = |name: &&Ident| {
        dropped.is_some_and(|dropped| dropped.contains(fold(name, dialect).as_str()))
    };
    Cow::Owned(AlterTableOperation::DropColumn {
        has_column_keyword: *has_column_keyword,
        column_names: column_names.iter().filter(goes).cloned().collect(),
        if_exists: *if_exists,
        drop_behavior: *drop_behavior,
    })
}

fn forget_primary_key(table: &mut RawTable) {
    for column in &mut table.columns {
        column.primary_key = false;
    }
}

pub(super) fn is_own_check(constraint: &TableConstraint) -> bool {
    matches!(constraint, TableConstraint::Check(check) if check.no_inherit)
}

pub(super) fn column_has_own_check(column: &ColumnDef) -> bool {
    let mut options = column.options.iter();
    options.any(|o| matches!(&o.option, ColumnOption::Check(check) if check.no_inherit))
}

fn forget_names(table: &mut RawTable) {
    if let Some(named) = table.named_checks.as_deref_mut() {
        named.unsure = true;
    }
}

fn drop_check(table: &mut RawTable, name: &str, dialect: SqlDialect) {
    match table.named_checks.as_deref_mut() {
        Some(named) => {
            let dropped = named.remove(name);
            forget_checks(table, &dropped, dialect);
        }
        None => forget_every_check(table),
    }
}

fn drop_checks_reading(table: &mut RawTable, column: &str, dialect: SqlDialect) {
    match table.named_checks.as_deref_mut() {
        Some(named) => {
            let dropped = named.drop_where(|check| check.reads.contains(column));
            forget_checks(table, &dropped, dialect);
        }
        None if matches!(dialect, SqlDialect::Postgres(_)) => forget_every_check(table),
        None => {}
    }
}

pub(super) fn forget_every_check(table: &mut RawTable) {
    for column in &mut table.columns {
        column.values = None;
    }
    table.nonnull_groups.clear();
    table.checks.clear();
}

fn forget_checks(table: &mut RawTable, dropped: &[Arc<NamedCheck>], dialect: SqlDialect) {
    for check in dropped {
        check
            .proof
            .iter()
            .for_each(|proof| forget_proofs(table, proof, dialect));
    }
    let kept = table.named_checks.iter().flat_map(|named| &named.checks);
    let kept: Vec<&Arc<NamedCheck>> = kept.collect();
    let read = |column: &&mut RawColumn| dropped.iter().any(|c| c.reads.contains(&column.name));
    for column in table.columns.iter_mut().filter(read) {
        column.values = None;
        let name = &column.name;
        let kept = kept.iter().filter(|check| check.reads.contains(name));
        for proof in kept.filter_map(|check| check.proof.as_deref()) {
            let found = values::check_values(proof, &|ident| fold(ident, dialect) == *name);
            add_values(&mut column.values, found);
        }
    }
}

fn forget_proofs(table: &mut RawTable, check: &Expr, dialect: SqlDialect) {
    for group in nonnull_groups(check, dialect) {
        let at = table.nonnull_groups.iter().position(|own| *own == group);
        at.map(|at| table.nonnull_groups.remove(at));
    }
    let discriminating = discriminating(check);
    let at = (table.checks.iter()).position(|own| Some(own) == discriminating.as_ref());
    at.map(|at| table.checks.remove(at));
}

fn rename_in_checks(table: &mut RawTable, old: &str, new: &str, dialect: SqlDialect) {
    let Some(mut named) = table.named_checks.take() else {
        let reads = |check: &Expr| columns_read(check, dialect, &|_| true).contains(old);
        table.checks.retain(|check| !reads(check));
        return;
    };
    for check in named.checks.iter_mut().filter(|c| c.reads.contains(old)) {
        let check = Arc::make_mut(check);
        check.reads.remove(old);
        check.reads.insert(new.to_string());
        if let Some(proof) = check.proof.as_deref_mut() {
            forget_proofs(table, proof, dialect);
            policies::rename_read(proof, old, new, dialect);
            add_proofs(table, proof, dialect);
        }
    }
    table.named_checks = Some(named);
}

fn rename_in_keys(table: &mut RawTable, old: &str, new: &str) {
    for constraint in table.not_null.iter_mut().filter(|c| c.column == old) {
        constraint.column = new.to_string();
    }
    let foreign = table.foreign_keys.iter_mut().map(|fk| &mut fk.key.columns);
    let unique = table.unique.iter_mut().map(|key| &mut key.columns);
    for column in foreign.chain(unique).flatten() {
        if column == old {
            *column = new.to_string();
        }
    }
    let indexed = table.indexes.iter_mut().flat_map(|raw| {
        raw.index
            .columns
            .iter_mut()
            .flatten()
            .chain(&mut raw.index.reads)
            .chain(&mut raw.predicate)
    });
    for column in indexed.filter(|column| *column == old) {
        *column = new.to_string();
    }
}

fn drop_not_null(table: &mut RawTable, key: &str, name: &str) {
    let column = match table.not_null.iter().position(|c| c.name == name) {
        Some(at) => table.not_null.remove(at).column,
        None => {
            let bare = key.split_once('.').map_or(key, |(_, bare)| bare);
            let unnamed = name
                .strip_prefix(bare)
                .and_then(|rest| rest.strip_prefix('_')?.strip_suffix("_not_null"));
            match unnamed {
                Some(column) => column.to_string(),
                None => return,
            }
        }
    };
    for column in table.columns.iter_mut().filter(|c| c.name == column) {
        column.not_null = column.primary_key;
    }
}

pub(super) fn named_not_null(table: &mut RawTable, column: &ColumnDef, dialect: SqlDialect) {
    if !matches!(dialect, SqlDialect::Postgres(_)) {
        return;
    }
    for option in &column.options {
        if let (Some(name), ColumnOption::NotNull) = (&option.name, &option.option) {
            table.not_null.push(NotNullConstraint {
                name: fold(name, dialect),
                column: fold(&column.name, dialect),
                valid: true,
                inherit: true,
            });
        }
    }
}

fn drop_foreign_key(table: &mut RawTable, name: &str) {
    let named = table
        .foreign_keys
        .iter()
        .any(|fk| fk.name.as_deref() == Some(name));
    table.foreign_keys.retain(|fk| match &fk.name {
        Some(own) => own != name,
        None => named,
    });
}

pub(super) fn drop_unique(table: &mut RawTable, name: &str) {
    let named = table
        .unique
        .iter()
        .any(|key| key.name.as_deref() == Some(name));
    table.unread_keys |= !named && table.unique.iter().any(|key| key.name.is_none());
    table.unique.retain(|key| match &key.name {
        Some(own) => own != name,
        None => named,
    });
}

pub(super) fn drop_index(table: &mut RawTable, name: &str) {
    drop_unique(table, name);
    table
        .indexes
        .retain(|raw| raw.name.as_deref() != Some(name));
}

pub(super) fn changes_columns(action: &[String], mentions_type: bool) -> bool {
    let word = |i: usize| action.get(i).map_or("", String::as_str);
    match word(0) {
        "add" | "drop" => !matches!(
            word(1),
            "constraint" | "primary" | "unique" | "check" | "foreign" | "exclude"
        ),
        "rename" => !matches!(word(1), "constraint" | "index" | "key"),
        "alter" => mentions_type,
        "set" => word(1) == "schema",
        "of" => true,
        _ => false,
    }
}
