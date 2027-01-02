use rustc_hash::{FxHashMap, FxHashSet};
use std::ops::ControlFlow;
use std::sync::Arc;

use sqlparser::ast::{
    ArgMode, ColumnOption, CommentDef, CreateAggregate, CreateAggregateArgs, CreateAggregateOption,
    CreateFunction, CreateTable, CreateTableLikeKind, CreateTableOptions, CreateView, DataType,
    Expr, FunctionCalledOnNull, FunctionReturnType, ObjectName, ObjectType, OperateFunctionArg,
    Query, Spanned, SqlOption, Statement, TableConstraint, TableFactor, Visit, Visitor,
};

use crate::analyzer::{called, canonical_type, extension_bit, typed, SqlDialect};
use crate::ddl::Like;
use crate::values::{self, Value};

use super::alter::{column_has_own_check, is_own_check, named_not_null};
use super::columns::{
    add_proofs, apply_check, column_named, is_rowid_type, mark_loose_primary_key, mark_primary_key,
    merge_columns, raw_column, unique_columns, unique_key, RawColumn,
};
use super::dependents::dropped_index;
use super::losses::rows_of;
use super::names::{fold, key_of, parts, type_key};
use super::policies;
use super::readers::Reader;
use super::state::{
    forget_values, name_check, primary_key, Commented, Loader, NamedChecks, Op, OpKind,
    RawForeignKey, RawFunction, RawOverloads, RawReturn, RawTable, Rel, TypeDef, MAX_RETRIED,
    MAX_WRITTEN,
};
use super::view_writes::{self, Shape, ViewKind};
use crate::column::{Column, Nulls, MAX_COLUMNS};

impl Loader {
    pub(super) fn run(&mut self, pending: Vec<Op>) {
        let last = self.search_path.clone();
        self.run_pending(pending);
        if self.search_path != last {
            self.set_search_path(last);
        }
    }

    fn run_pending(&mut self, mut pending: Vec<Op>) {
        let mut retried = 0;
        loop {
            if self.exhausted() {
                if !pending.is_empty() {
                    let waiting = format!("{} statements waiting on others", pending.len());
                    self.skipped.push(("limit", waiting));
                }
                return;
            }
            let mut progress = false;
            let mut next = Vec::new();
            retried += pending.iter().map(|op| op.size).sum::<usize>();
            for op in pending {
                if !self.exhausted() && self.apply(&op, false) {
                    progress = true;
                } else {
                    next.push(op);
                }
            }
            pending = next;
            if pending.is_empty() {
                return;
            }
            if progress && retried <= MAX_RETRIED + 2 * self.allowance {
                continue;
            }
            let is_table = |op: &Op| matches!(op.kind, OpKind::Table(..));
            if pending.iter().any(is_table) {
                pending.retain(|op| match &op.kind {
                    OpKind::Table(create, _) => {
                        self.give_up(create, &op.path);
                        false
                    }
                    _ => true,
                });
            } else if pending
                .iter()
                .any(|op| !matches!(op.kind, OpKind::View(..)))
            {
                pending.retain(|op| matches!(op.kind, OpKind::View(..)));
            } else {
                pending.retain(|op| {
                    if self.exhausted() {
                        return true;
                    }
                    if !self.apply(op, false) {
                        self.apply(op, true);
                    }
                    false
                });
                if pending.is_empty() {
                    return;
                }
            }
        }
    }

    pub(super) fn apply(&mut self, op: &Op, force: bool) -> bool {
        if *op.path != self.search_path {
            self.set_search_path(op.path.to_vec());
        }
        let path = Arc::clone(&op.path);
        self.at = op.at.clone();
        let blocked = match &op.kind {
            OpKind::Table(create, likes) => !self.create_table(create, likes, &path),
            OpKind::View(view, table) => !self.create_view(view, *table, &path, force),
            OpKind::Domain(name, base, values, not_null) => {
                let def = TypeDef::Domain(base.clone(), values.clone(), *not_null);
                self.define_type(&self.new_key(name, &path), def);
                false
            }
            OpKind::Type(name, def) => {
                self.define_type(&self.new_key(name, &path), def.clone());
                false
            }
            OpKind::AlterTable(alter) => !self.alter_table(alter, &path),
            OpKind::NotNull(table, not_null) => !self.add_not_null(table, not_null, &path),
            OpKind::Unenforce(table, name) => !self.unenforce(table, name, &path),
            OpKind::AlterType(alter) => !self.alter_type(alter, &path),
            OpKind::AlterComposite(alter) => !self.alter_composite(alter, &path),
            OpKind::Drop(stmt) => {
                self.drop_objects(stmt, &path);
                false
            }
            OpKind::Function(create) => {
                self.create_function(create, &path);
                false
            }
            OpKind::Aggregate(create) => {
                self.create_aggregate(create, &path);
                false
            }
            OpKind::Extension(name, schema) => {
                if extension_bit(name) != 0 {
                    self.cache = None;
                    let schema = schema
                        .clone()
                        .unwrap_or_else(|| self.default_schema(&path).to_string());
                    self.extensions.insert(name.clone(), schema);
                }
                false
            }
            OpKind::Taint(what, name) => !self.taint(*what, name, &path),
            OpKind::Comment(target, text) => !self.comment(target, text.as_deref(), &path),
            OpKind::UniqueIndex(name, unique) => {
                let Some(key) = self.table_key(name, &path) else {
                    return false;
                };
                self.change_table(key, |table| table.unique.push(unique.clone()));
                false
            }
            OpKind::UnreadKey(name) => {
                let Some(key) = self.table_key(name, &path) else {
                    return false;
                };
                self.change_table(key, |table| table.unread_keys = true);
                false
            }
            OpKind::Index(name, index) => {
                let Some(key) = self.table_key(name, &path) else {
                    return false;
                };
                self.change_table(key, |table| table.indexes.push(index.clone()));
                false
            }
            OpKind::RenameIndex(old, new) => {
                let index = old.last().cloned().unwrap_or_default();
                self.on_index(&index, old.iter().rev().nth(1), &path, |_, table| {
                    let unique = table.unique.iter_mut().map(|key| &mut key.name);
                    let names = unique.chain(table.indexes.iter_mut().map(|raw| &mut raw.name));
                    for name in names.flatten().filter(|name| **name == index) {
                        *name = new.clone();
                    }
                });
                false
            }
            OpKind::RowTrigger(trigger) => {
                let Some(key) = self.table_key(&trigger.table, &path) else {
                    return false;
                };
                let name = trigger.name.last().map(|name| name.to_lowercase());
                let name = name.unwrap_or_default();
                self.change_table(key, |table| {
                    if trigger.events.insert {
                        for column in &mut table.columns {
                            column.has_default = true;
                        }
                    }
                    table.row_triggers.retain(|(other, _)| *other != name);
                    table.row_triggers.push((name, trigger.events));
                });
                false
            }
            OpKind::InsteadOf(instead) => {
                let key = match (
                    self.lookup(&self.relations, &instead.view, &path),
                    &instead.view[..],
                ) {
                    (Some(key), _) => key,
                    (None, [only]) => format!("{}.{only}", self.default_schema(&path)),
                    (None, parts) if self.postgres => key_of(parts, self.dialect),
                    (None, parts) => format!("public.{}", parts.last().map_or("", String::as_str)),
                };
                let entries = self.instead.entry(key).or_default();
                entries.retain(|entry| entry.name != instead.name || entry.rule != instead.rule);
                entries.push(instead.clone());
                false
            }
            OpKind::Policy(table, stmt) => {
                let Some(key) = self.table_key(table, &path) else {
                    return false;
                };
                let (dialect, at) = (self.dialect, self.at.clone());
                self.change_table(key, |table| {
                    policies::apply(&mut table.policies, stmt, dialect, at);
                });
                false
            }
            OpKind::DropTrigger(name, table) => {
                let name = name.last().cloned().unwrap_or_default();
                let fires =
                    |table: &RawTable| table.row_triggers.iter().any(|(other, _)| *other == name);
                let keys: Vec<String> = match table {
                    Some(table) => self
                        .table_of(table, &path)
                        .filter(|(_, table)| fires(table))
                        .map(|(key, _)| key)
                        .into_iter()
                        .collect(),
                    None => self
                        .relations
                        .iter()
                        .filter(|(_, rel)| rel.table().is_some_and(fires))
                        .map(|(key, _)| key.clone())
                        .collect(),
                };
                for key in keys {
                    self.change_table(key, |table| {
                        table.row_triggers.retain(|(other, _)| *other != name);
                    });
                }
                let view = table
                    .as_ref()
                    .and_then(|table| self.lookup(&self.relations, table, &path));
                for (key, entries) in &mut self.instead {
                    if view.as_ref().is_none_or(|view| view == key) {
                        entries.retain(|entry| entry.name.last() != Some(&name));
                    }
                }
                false
            }
        };
        !blocked
    }

    fn on_index(
        &mut self,
        index: &str,
        schema: Option<&String>,
        path: &[String],
        mut change: impl FnMut(&str, &mut RawTable),
    ) {
        let holds = |table: &RawTable| {
            let unique = table.unique.iter().map(|key| &key.name);
            let mut names = unique.chain(table.indexes.iter().map(|raw| &raw.name));
            names.any(|name| name.as_deref() == Some(index))
        };
        let schemas = match schema {
            Some(schema) => std::slice::from_ref(schema),
            None => path,
        };
        let owner = schemas.iter().find_map(|schema| {
            let prefix = format!("{schema}.");
            let mut tables = self
                .relations
                .iter()
                .filter(|(key, _)| key.starts_with(&prefix));
            tables
                .any(|(_, rel)| rel.table().is_some_and(holds))
                .then_some(prefix)
        });
        let mut changed = Vec::new();
        for (key, rel) in &mut self.relations {
            let within = owner.as_ref().is_none_or(|prefix| key.starts_with(prefix));
            if let (Rel::Table(table), true) = (rel, within) {
                if holds(table) {
                    change(key, Arc::make_mut(table));
                    changed.push(key.clone());
                }
            }
        }
        for key in changed {
            self.refresh_relation(key);
        }
    }

    pub(super) fn give_up(&mut self, create: &CreateTable, path: &[String]) {
        self.give_up_as("table", create, path);
    }

    fn give_up_as(&mut self, kind: &'static str, create: &CreateTable, path: &[String]) {
        let key = self.new_key(&create.name, path);
        self.define(&key, table_comment(create), false);
        self.skipped.push((kind, create.name.to_string()));
        self.set_relation(
            key,
            Some(Rel::Table(Arc::new(RawTable {
                unknown: true,
                ..RawTable::default()
            }))),
        );
    }

    fn copy_like(
        &mut self,
        table: &mut RawTable,
        source: &[String],
        create: &CreateTable,
        path: &[String],
    ) -> Option<bool> {
        let Some((_, from_table)) = self.table_of(source, path) else {
            return Some(false);
        };
        if self.too_wide(table.columns.len() + from_table.columns.len()) {
            self.give_up_as("limit", create, path);
            return Some(true);
        }
        table.unknown |= from_table.unknown;
        table.unread_keys = true;
        let copied = from_table.columns.iter().map(|column| RawColumn {
            inherited: false,
            at: 0..0,
            number: 0,
            ..column.clone()
        });
        merge_columns(&mut table.columns, copied.collect::<Vec<_>>());
        None
    }

    pub(super) fn create_table(
        &mut self,
        create: &CreateTable,
        likes: &[Like],
        path: &[String],
    ) -> bool {
        let key = self.new_key(&create.name, path);
        if create.if_not_exists && self.relations.contains_key(&key) {
            return true;
        }
        let mut table = RawTable::default();
        if let Some(done) = self.inherit_columns(&mut table, create, path) {
            return done;
        }
        if let Some(done) = self.copy_like_clause(&mut table, create, path) {
            return done;
        }
        if let Some(done) = self.declare_columns(&mut table, create, likes, path) {
            return done;
        }
        for column in &create.columns {
            named_not_null(&mut table, column, self.dialect);
        }
        table.own_checks = has_own_checks(create);
        let loose_keys =
            self.dialect == SqlDialect::Sqlite && create.sqlite_table_options.options.is_empty();
        if loose_keys {
            self.loosen_sqlite_keys(&mut table, create);
        }
        if self.postgres && table.parents.is_empty() && likes.is_empty() && create.like.is_none() {
            table.named_checks = Some(Box::new(NamedChecks::new(checks_before_columns(create))));
        }
        let bare = key.split_once('.').map_or(key.as_str(), |(_, name)| name);
        self.apply_constraints(&mut table, create, bare, loose_keys);
        self.collect_unique(&mut table, create);
        if !has_other_engine(create) {
            table.foreign_keys = self.declared_foreign_keys(create, &key, &table, path);
        }
        if create.query.is_none() && !table.columns.is_empty() {
            self.define(&key, table_comment(create), false);
            self.set_relation(key, Some(Rel::Table(Arc::new(table))));
        }
        true
    }

    fn inherit_columns(
        &mut self,
        table: &mut RawTable,
        create: &CreateTable,
        path: &[String],
    ) -> Option<bool> {
        if !self.postgres {
            return None;
        }
        let mut sources: Vec<Vec<String>> = create
            .inherits
            .iter()
            .flatten()
            .map(|name| parts(name, self.dialect))
            .collect();
        sources.extend(
            create
                .partition_of
                .as_ref()
                .map(|name| parts(name, self.dialect)),
        );
        for source in &sources {
            let Some((parent, parent_table)) = self.table_of(source, path) else {
                return Some(false);
            };
            if self.too_wide(table.columns.len() + parent_table.columns.len()) {
                self.give_up_as("limit", create, path);
                return Some(true);
            }
            table.unknown |= parent_table.unknown;
            table.unread_keys = true;
            let inherited = parent_table.columns.iter().cloned().map(|mut column| {
                column.inherited = true;
                column.values = column.values.filter(|_| !parent_table.own_checks);
                column
            });
            merge_columns(&mut table.columns, inherited);
            for constraint in &parent_table.not_null {
                if constraint.inherit {
                    table.not_null.push(constraint.clone());
                } else {
                    for column in table
                        .columns
                        .iter_mut()
                        .filter(|c| c.name == constraint.column)
                    {
                        column.not_null = column.primary_key;
                    }
                }
            }
            table.parents.push(parent);
            table.partition = create.partition_of.is_some();
        }
        None
    }

    fn copy_like_clause(
        &mut self,
        table: &mut RawTable,
        create: &CreateTable,
        path: &[String],
    ) -> Option<bool> {
        if let (
            true,
            Some(CreateTableLikeKind::Parenthesized(like) | CreateTableLikeKind::Plain(like)),
        ) = (
            self.postgres || matches!(self.dialect, SqlDialect::MySql(_)),
            &create.like,
        ) {
            let source = parts(&like.name, self.dialect);
            return self.copy_like(table, &source, create, path);
        }
        None
    }

    fn declare_columns(
        &mut self,
        table: &mut RawTable,
        create: &CreateTable,
        likes: &[Like],
        path: &[String],
    ) -> Option<bool> {
        let mut declared = Vec::with_capacity(create.columns.len());
        for column in &create.columns {
            let like = (!likes.is_empty())
                .then(|| fold(&column.name, self.dialect))
                .and_then(|name| likes.iter().find(|(placeholder, _)| *placeholder == name))
                .map(|(_, source)| source);
            if let Some(source) = like {
                merge_columns(&mut table.columns, declared.drain(..));
                if let Some(done) = self.copy_like(table, source, create, path) {
                    return Some(done);
                }
            } else if column.data_type != DataType::Unspecified
                || self.dialect == SqlDialect::Sqlite
            {
                declared.push(raw_column(column, self.dialect));
            }
        }
        merge_columns(&mut table.columns, declared);
        None
    }

    fn loosen_sqlite_keys(&self, table: &mut RawTable, create: &CreateTable) {
        for def in &create.columns {
            let keyed = def
                .options
                .iter()
                .any(|o| matches!(o.option, ColumnOption::PrimaryKey(_)));
            let declared = def
                .options
                .iter()
                .any(|o| matches!(o.option, ColumnOption::NotNull));
            let name = fold(&def.name, self.dialect);
            let loose = keyed && !declared && !is_rowid_type(&def.data_type);
            if let Some(column) = table
                .columns
                .iter_mut()
                .find(|c| c.name == name)
                .filter(|_| loose)
            {
                column.not_null = false;
            }
        }
    }

    fn apply_constraints(
        &self,
        table: &mut RawTable,
        create: &CreateTable,
        bare: &str,
        loose_keys: bool,
    ) {
        for def in &create.columns {
            for option in &def.options {
                if let ColumnOption::Check(check) = &option.option {
                    add_proofs(table, &check.expr, self.dialect);
                    let name = check.name.as_ref().or(option.name.as_ref());
                    name_check(table, bare, name, &check.expr, self.dialect);
                }
            }
        }
        for constraint in &create.constraints {
            if let TableConstraint::Check(check) = constraint {
                apply_check(&mut table.columns, &check.expr, self.dialect);
                add_proofs(table, &check.expr, self.dialect);
                let name = check.name.as_ref();
                name_check(table, bare, name, &check.expr, self.dialect);
            }
            let TableConstraint::PrimaryKey(pk) = constraint else {
                continue;
            };
            if let ([key], SqlDialect::Sqlite) = (pk.columns.as_slice(), self.dialect) {
                if let Expr::Identifier(ident) = &key.column.expr {
                    let name = fold(ident, self.dialect);
                    if let Some(column) = table.columns.iter_mut().find(|c| c.name == name) {
                        column.has_default |= is_rowid_type(&column.ty);
                    }
                }
            }
            if loose_keys
                && !(pk.columns.len() == 1
                    && column_named(&table.columns, &pk.columns[0].column.expr, self.dialect)
                        .is_some_and(|c| is_rowid_type(&c.ty)))
            {
                for (position, index_column) in pk.columns.iter().enumerate() {
                    mark_loose_primary_key(
                        &mut table.columns,
                        &index_column.column.expr,
                        self.dialect,
                        position,
                    );
                }
                continue;
            }
            for (position, index_column) in pk.columns.iter().enumerate() {
                let expr = &index_column.column.expr;
                mark_primary_key(&mut table.columns, expr, self.dialect, position);
            }
        }
    }

    fn collect_unique(&self, table: &mut RawTable, create: &CreateTable) {
        for def in &create.columns {
            table.unique.extend(unique_columns(def, self.dialect));
        }
        for constraint in &create.constraints {
            if let TableConstraint::Unique(unique) = constraint {
                let name = unique.name.as_ref().or(unique.index_name.as_ref());
                table
                    .unique
                    .extend(unique_key(name, &unique.columns, self.dialect));
            }
        }
    }

    fn declared_foreign_keys(
        &mut self,
        create: &CreateTable,
        key: &str,
        table: &RawTable,
        path: &[String],
    ) -> Vec<RawForeignKey> {
        let column_keys = create.columns.iter().flat_map(|def| {
            def.options
                .iter()
                .filter_map(move |option| match &option.option {
                    ColumnOption::ForeignKey(fk) => Some((fk, vec![def.name.clone()])),
                    _ => None,
                })
        });
        let table_keys = create
            .constraints
            .iter()
            .filter_map(|constraint| match constraint {
                TableConstraint::ForeignKey(fk) => Some((fk, fk.columns.clone())),
                _ => None,
            });
        column_keys
            .chain(table_keys)
            .map(|(fk, columns)| self.foreign_key(fk, &columns, key, table, path, true))
            .collect()
    }

    pub(super) fn define(&mut self, key: &str, comment: Option<Box<str>>, keep: bool) {
        let at = self.at.clone();
        let defined = self.defined.entry(key.to_string()).or_default();
        defined.at = at;
        if !keep {
            defined.comments = None;
        }
        if comment.is_some() {
            defined.comments.get_or_insert_default().relation = comment;
        }
    }

    pub(super) fn comment(
        &mut self,
        target: &Commented,
        text: Option<&str>,
        path: &[String],
    ) -> bool {
        let (name, column) = match target {
            Commented::Relation(name) => (name, None),
            Commented::Column(name, column) => (name, Some(column)),
        };
        let Some(key) = self.lookup(&self.relations, name, path) else {
            return false;
        };
        let text: Option<Box<str>> = text.map(Into::into);
        match (column, self.relations.get(&key)) {
            (None, _) => match self.defined.get_mut(&key) {
                Some(defined) => defined.comments.get_or_insert_default().relation = text,
                None => return true,
            },
            (Some(column), Some(Rel::Table(table))) => {
                if !table.columns.iter().any(|c| c.name == *column) {
                    return false;
                }
                self.change_table(key, |table| {
                    (table.columns.iter_mut())
                        .filter(|c| c.name == *column)
                        .for_each(|found| found.set_rare(|rare| rare.comment = text.clone()));
                });
            }
            (Some(column), _) => self.defined.get_mut(&key).into_iter().for_each(|defined| {
                let columns = &mut defined.comments.get_or_insert_default().view_columns;
                columns.retain(|(name, _)| name != column);
                columns.extend(text.clone().map(|text| (column.clone(), text)));
            }),
        }
        true
    }

    pub(super) fn resolve_foreign_keys(&mut self) {
        let mut found = FxHashMap::default();
        for (key, rel) in &self.relations {
            let Some(table) = rel.table() else { continue };
            let targets: Vec<_> = table
                .foreign_keys
                .iter()
                .filter_map(|fk| {
                    let (parts, path) = fk.waiting.as_deref()?;
                    Some(self.table_of(parts, path).map(|(target, columns_of)| {
                        let referred = fk.key.referred.is_empty().then(|| primary_key(columns_of));
                        (target, referred)
                    }))
                })
                .collect();
            if !targets.is_empty() {
                found.insert(key.clone(), targets);
            }
        }
        if found.is_empty() {
            return;
        }
        self.cache = None;
        for (key, rel) in &mut self.relations {
            let (Rel::Table(table), Some(targets)) = (rel, found.remove(key)) else {
                continue;
            };
            let mut targets = targets.into_iter();
            Arc::make_mut(table).foreign_keys.retain_mut(|fk| {
                if fk.waiting.take().is_none() {
                    return true;
                }
                let Some((target, referred)) = targets.next().flatten() else {
                    return false;
                };
                fk.key.table = target;
                if let Some(referred) = referred {
                    fk.key.referred = referred;
                }
                true
            });
        }
    }

    pub(super) fn create_view(
        &mut self,
        view: &CreateView,
        table: bool,
        path: &Arc<Vec<String>>,
        force: bool,
    ) -> bool {
        if view.if_not_exists && self.relations.contains_key(&self.new_key(&view.name, path)) {
            return true;
        }
        let (sources, undefined_calls) = self.view_sources(&view.query, path);
        if !force && sources.is_none() {
            return false;
        }
        let key = self.new_key(&view.name, path);
        let dialect = self.dialect;
        let mut columns = self.type_view(view, sources.as_deref().unwrap_or_default());
        if table {
            for column in &mut columns {
                forget_values(column, dialect);
                let constant = column.python_type.as_deref().and_then(values::parse);
                if let (None, Some(first)) = (
                    &column.sql_type,
                    constant.and_then(|v| v.into_iter().next()),
                ) {
                    let sql = match first {
                        Value::Str(_) => "TEXT",
                        Value::Int(_) => "INT",
                    };
                    (column.python_type, column.sql_type) = typed(sql.to_string(), None, dialect);
                }
                if !matches!(dialect, SqlDialect::MySql(_)) {
                    column.set_nulls(Nulls::NULLABLE);
                }
            }
        }
        if !force && undefined_calls && columns.iter().any(|c| c.python_type.is_none()) {
            return false;
        }
        match table {
            true => self.views.remove(&key),
            false => {
                self.remember_view(&key, path, sources.unwrap_or_default(), &columns);
                let kind = self.view_kind(view, &columns, path);
                self.views.insert(key.clone(), kind)
            }
        };
        self.define(&key, None, true);
        self.set_relation(key, Some(Rel::View(columns)));
        true
    }

    fn view_kind(&self, view: &CreateView, columns: &[Column], path: &[String]) -> ViewKind {
        let (base, expressions) = match view_writes::shape(view, columns) {
            Shape::Materialized => return ViewKind::Materialized,
            Shape::ReadOnly => return ViewKind::ReadOnly,
            Shape::Unknown => return ViewKind::Unknown,
            Shape::OneSource(base, expressions) => (base, expressions),
        };
        let found = self.lookup(&self.relations, &parts(base, self.dialect), path);
        match found
            .as_ref()
            .map(|key| (key, self.relations.get(key), self.views.get(key)))
        {
            Some((key, Some(Rel::Table(_)), _)) => ViewKind::Updatable {
                base: key.rsplit('.').next().unwrap_or(key).to_string(),
                expressions,
            },
            Some((_, Some(Rel::View(_)), Some(ViewKind::Materialized))) => ViewKind::ReadOnly,
            _ => ViewKind::Unknown,
        }
    }

    pub(super) fn view_sources(
        &self,
        query: &Query,
        path: &[String],
    ) -> (Option<Vec<String>>, bool) {
        struct Sources {
            relations: Vec<ObjectName>,
            calls: Vec<ObjectName>,
            functions: Vec<ObjectName>,
            ctes: FxHashSet<String>,
            dialect: SqlDialect,
        }
        impl Visitor for Sources {
            type Break = ();
            fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
                if let Some(with) = &query.with {
                    for cte in &with.cte_tables {
                        self.ctes.insert(fold(&cte.alias.name, self.dialect));
                    }
                }
                ControlFlow::Continue(())
            }
            fn pre_visit_relation(&mut self, relation: &ObjectName) -> ControlFlow<()> {
                self.relations.push(relation.clone());
                ControlFlow::Continue(())
            }
            fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
                if let Expr::Function(func) = expr {
                    self.calls.push(func.name.clone());
                }
                ControlFlow::Continue(())
            }
            fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<()> {
                let name = called(factor).map(|(name, _)| name);
                self.functions.extend(name.cloned());
                ControlFlow::Continue(())
            }
        }
        let mut sources = Sources {
            relations: Vec::new(),
            calls: Vec::new(),
            functions: Vec::new(),
            ctes: FxHashSet::default(),
            dialect: self.dialect,
        };
        let _ = query.visit(&mut sources);
        let function = |parts: &[String]| {
            let key = self.lookup(&self.functions, parts, path)?;
            Some(rows_of(&key))
        };
        let read = |name: &ObjectName| {
            let parts = parts(name, self.dialect);
            let cte = parts.len() == 1 && sources.ctes.contains(&parts[0]);
            let relation = self.lookup(&self.relations, &parts, path);
            let known = cte || self.lookup(&self.functions, &parts, path).is_some();
            relation.or_else(|| known.then(String::new))
        };
        let functions = sources.functions.iter();
        let functions = functions.filter_map(|name| function(&parts(name, self.dialect)));
        let relations = sources.relations.iter().map(read);
        let relations = relations.chain(functions.map(Some)).collect();
        let undefined_calls = sources.calls.iter().any(|name| {
            self.lookup(&self.functions, &parts(name, self.dialect), path)
                .is_none()
        });
        (relations, undefined_calls)
    }

    pub(super) fn allow(&mut self, schema: &str) {
        self.allowance = schema.len() / 2;
    }

    fn define_type(&mut self, key: &str, def: TypeDef) {
        let renamed = self.type_aliases.remove(key);
        self.enum_labels.remove(key);
        self.types.insert(key.to_string(), def);
        if renamed.is_some() {
            self.cache = None;
        }
        self.refresh_type(key);
    }

    fn drop_type(&mut self, key: &str) {
        self.enum_labels.remove(key);
        self.types.remove(key);
        self.refresh_type(key);
    }

    pub(super) fn exhausted(&self) -> bool {
        self.written > MAX_WRITTEN + self.allowance
    }

    pub(super) fn drop_objects(&mut self, stmt: &Statement, path: &[String]) {
        if let Statement::Drop {
            object_type,
            names,
            cascade,
            ..
        } = stmt
        {
            for name in names {
                let name_parts = parts(name, self.dialect);
                match object_type {
                    ObjectType::Table | ObjectType::View | ObjectType::MaterializedView => {
                        if let Some(key) = self.lookup(&self.relations, &name_parts, path) {
                            self.drop_table(&key);
                        }
                    }
                    ObjectType::Index => {
                        let index = name_parts.last().cloned().unwrap_or_default();
                        let schema = name_parts.iter().rev().nth(1);
                        let mut dropped = Vec::new();
                        self.on_index(&index, schema, path, |key, table| {
                            dropped.push((key.to_string(), dropped_index(table, &index)));
                            table.unique.retain(|key| key.name.as_ref() != Some(&index));
                            table
                                .indexes
                                .retain(|raw| raw.name.as_ref() != Some(&index));
                        });
                        let at = self.stamp();
                        for (key, keys) in dropped.into_iter().filter(|_| *cascade) {
                            self.lose_keys(at, &key, &keys);
                        }
                    }
                    ObjectType::Type => {
                        if let Some(key) = self.lookup(&self.types, &name_parts, path) {
                            self.drop_type(&key);
                        }
                    }
                    ObjectType::Schema => {
                        self.cache = None;
                        let schema = name_parts.last().map_or("", String::as_str);
                        let prefix = format!("{schema}.");
                        let mut dropped = Vec::new();
                        self.relations.retain(|key, _| {
                            let kept = !key.starts_with(&prefix);
                            dropped.extend((!kept).then(|| key.clone()));
                            kept
                        });
                        for key in dropped {
                            self.drop_table(&key);
                        }
                        self.defined.retain(|key, _| !key.starts_with(&prefix));
                        self.held = self.relations.values().map(Rel::width).sum();
                        self.types.retain(|key, _| !key.starts_with(&prefix));
                        self.enum_labels.retain(|key, _| !key.starts_with(&prefix));
                        self.functions.retain(|key, _| !key.starts_with(&prefix));
                        self.extensions
                            .retain(|_, within| within.as_str() != schema);
                    }
                    _ => {}
                }
            }
        }
        if let Statement::DropExtension(drop) = stmt {
            for name in &drop.names {
                let known = self.extensions.remove(&fold(name, self.dialect));
                if known.is_some() {
                    self.cache = None;
                }
            }
        }
        if let Statement::DropDomain(drop) = stmt {
            if let Some(key) = self.lookup(&self.types, &parts(&drop.name, self.dialect), path) {
                self.drop_type(&key);
            }
        }
        if let Statement::DropFunction(drop) = stmt {
            for desc in &drop.func_desc {
                let Some(key) =
                    self.lookup(&self.functions, &parts(&desc.name, self.dialect), path)
                else {
                    continue;
                };
                let wanted = desc.args.as_ref().map(|args| {
                    args.iter()
                        .filter(|a| !matches!(a.mode, Some(ArgMode::Out)))
                        .map(|a| a.data_type.clone())
                        .collect::<Vec<_>>()
                });
                let wanted = wanted.map(|args| signature(&args, self.dialect));
                let overloads = self.functions.entry(key.clone()).or_default();
                match &wanted {
                    Some(wanted) => overloads.remove(wanted),
                    None => *overloads = RawOverloads::default(),
                }
                if overloads.is_empty() {
                    self.functions.remove(&key);
                }
                self.refresh_function(key);
            }
        }
    }

    pub(super) fn create_function(&mut self, create: &CreateFunction, path: &[String]) {
        let key = self.new_key(&create.name, path);
        let args = create.args.as_deref().unwrap_or(&[]);
        let inputs: Vec<_> = args
            .iter()
            .filter(|arg| !matches!(arg.mode, Some(ArgMode::Out)))
            .collect();
        let outs: Vec<(String, DataType)> = args
            .iter()
            .filter(|arg| matches!(arg.mode, Some(ArgMode::Out | ArgMode::InOut)))
            .enumerate()
            .map(|(i, arg)| {
                (
                    arg.name
                        .as_ref()
                        .map_or_else(|| format!("column{}", i + 1), |n| fold(n, self.dialect)),
                    arg.data_type.clone(),
                )
            })
            .collect();
        let returns = match &create.return_type {
            Some(FunctionReturnType::DataType(DataType::Table(Some(columns)))) => {
                Some(RawReturn::Rows(
                    columns
                        .iter()
                        .map(|c| (fold(&c.name, self.dialect), c.data_type.clone()))
                        .collect(),
                ))
            }
            Some(FunctionReturnType::DataType(dt)) if outs.len() < 2 => {
                Some(RawReturn::Scalar(dt.clone()))
            }
            Some(FunctionReturnType::SetOf(dt)) => Some(RawReturn::SetOf(dt.clone())),
            _ if outs.len() >= 2 => Some(RawReturn::Rows(outs)),
            _ if outs.len() == 1 => Some(RawReturn::Scalar(outs[0].1.clone())),
            _ => None,
        };
        let Some(returns) = returns
            .filter(|returns| !matches!(returns, RawReturn::Rows(c) if c.len() > MAX_COLUMNS))
        else {
            self.functions.entry(key.clone()).or_default();
            self.unknown_functions.insert(key.clone());
            self.refresh_function(key);
            return;
        };
        let args: Vec<_> = inputs.iter().map(|a| a.data_type.clone()).collect();
        let function = RawFunction {
            args,
            required: inputs
                .iter()
                .filter(|a| a.default_expr.is_none() && !matches!(a.mode, Some(ArgMode::Variadic)))
                .count(),
            variadic: inputs
                .iter()
                .any(|a| matches!(a.mode, Some(ArgMode::Variadic))),
            returns,
            strict: matches!(
                create.called_on_null,
                Some(FunctionCalledOnNull::Strict | FunctionCalledOnNull::ReturnsNullOnNullInput)
            ),
            aggregate: false,
        };
        self.add_function(key, function);
    }

    pub(super) fn create_aggregate(&mut self, create: &CreateAggregate, path: &[String]) {
        let (mut state, mut finished, mut base) = (None, None, None);
        for option in &create.options {
            match option {
                CreateAggregateOption::StateDataType(ty) => state = Some(ty),
                CreateAggregateOption::FinalFunction(name) => finished = Some(name),
                CreateAggregateOption::BaseType(ty) => base = Some(ty),
                _ => {}
            }
        }
        let given: &[OperateFunctionArg] = match &create.args {
            CreateAggregateArgs::List(args) => args,
            CreateAggregateArgs::OrderedSet { direct, .. } => direct,
            CreateAggregateArgs::Star | CreateAggregateArgs::Legacy => &[],
        };
        let whole = match &create.args {
            CreateAggregateArgs::Star => Some(DataType::Unspecified),
            _ => base.cloned(),
        };
        let returns = match finished {
            Some(name) => self
                .lookup(&self.functions, &parts(name, self.dialect), path)
                .and_then(|key| {
                    let mut overloads = self.functions.get(&key)?.iter();
                    let only = overloads.next().filter(|_| overloads.next().is_none());
                    Some(only?.returns.clone())
                }),
            None => state.cloned().map(RawReturn::Scalar),
        };
        let variadic = |arg: &&OperateFunctionArg| matches!(arg.mode, Some(ArgMode::Variadic));
        let args: Vec<_> = (given.iter().map(|arg| arg.data_type.clone()))
            .chain(whole.clone())
            .collect();
        let function = RawFunction {
            required: given.iter().filter(|arg| !variadic(arg)).count()
                + usize::from(whole.is_some()),
            variadic: given.iter().any(|arg| variadic(&arg)),
            args,
            returns: returns.unwrap_or(RawReturn::Scalar(DataType::Unspecified)),
            strict: false,
            aggregate: true,
        };
        self.add_function(self.new_key(&create.name, path), function);
    }

    fn add_function(&mut self, key: String, function: RawFunction) {
        self.unknown_functions.remove(&key);
        self.losses.linked.remove(&key);
        let dialect = self.dialect;
        if let RawReturn::Scalar(ty) | RawReturn::SetOf(ty) = &function.returns {
            if let Some(name) = type_key(ty, dialect) {
                self.returned_by
                    .entry(name)
                    .or_default()
                    .insert(key.clone());
            }
        }
        self.readers.function(&key, &function, dialect);
        self.outdate(Reader::Function(key.clone()));
        let signature = signature(&function.args, dialect);
        let overloads = self.functions.entry(key.clone()).or_default();
        overloads.add(signature, function);
        self.refresh_function(key);
    }
}

fn signature(args: &[DataType], dialect: SqlDialect) -> Box<str> {
    let types: Vec<_> = args.iter().map(|ty| canonical_type(ty, dialect)).collect();
    types.join("\n").into()
}

fn has_own_checks(create: &CreateTable) -> bool {
    let columns = create.columns.iter().any(column_has_own_check);
    columns || create.constraints.iter().any(is_own_check)
}

fn has_other_engine(create: &CreateTable) -> bool {
    matches!(&create.table_options, CreateTableOptions::Plain(options)
        if options.iter().any(|option| matches!(option,
            SqlOption::NamedParenthesizedList(list)
                if list.key.value.eq_ignore_ascii_case("engine")
                    && list.name.as_ref().is_some_and(|name| !name.value.eq_ignore_ascii_case("innodb")))))
}

fn table_comment(create: &CreateTable) -> Option<Box<str>> {
    let (CreateTableOptions::Plain(options) | CreateTableOptions::With(options)) =
        &create.table_options
    else {
        return None;
    };
    options
        .iter()
        .find_map(|option| match option {
            SqlOption::Comment(CommentDef::WithEq(text) | CommentDef::WithoutEq(text)) => {
                Some(text)
            }
            _ => None,
        })
        .filter(|text| !text.is_empty())
        .map(|text| text.as_str().into())
}

fn checks_before_columns(create: &CreateTable) -> bool {
    let last_column = create.columns.last().map(|c| c.name.span.start);
    create.constraints.iter().any(|c| match (c, last_column) {
        (TableConstraint::Check(check), Some(column)) => {
            let at = check.expr.span().start;
            (at.line, at.column) < (column.line, column.column)
        }
        _ => false,
    })
}
