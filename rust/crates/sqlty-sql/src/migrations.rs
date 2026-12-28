//! What the new statements of a PostgreSQL migration lock, as `sqlty breaking` reports it.
//!
//! A statement is new when the baseline schema does not have it, compared without layout and
//! comments. Each new statement is judged against the tables the baseline and the earlier
//! statements define: a table created by a new statement is empty, so nothing it does to it
//! blocks anyone. Statements sqlparser does not read (`DROP INDEX CONCURRENTLY`, `REINDEX`,
//! `CLUSTER`, `DETACH PARTITION`, `CREATE INDEX ... TABLESPACE`) are judged by their tokens.
//!
//! Lock levels and rewrites follow the PostgreSQL 17 documentation of
//! [`ALTER TABLE`](https://www.postgresql.org/docs/17/sql-altertable.html),
//! [`CREATE INDEX`](https://www.postgresql.org/docs/17/sql-createindex.html),
//! [`REINDEX`](https://www.postgresql.org/docs/17/sql-reindex.html),
//! [`CLUSTER`](https://www.postgresql.org/docs/17/sql-cluster.html),
//! [`VACUUM`](https://www.postgresql.org/docs/17/sql-vacuum.html),
//! [`REFRESH MATERIALIZED VIEW`](https://www.postgresql.org/docs/17/sql-refreshmaterializedview.html)
//! and [explicit locking](https://www.postgresql.org/docs/17/explicit-locking.html). Every lock
//! a statement takes that blocks writes is named with its mode and what that mode blocks.

mod doubts;
mod dynamic_execute;
mod facts;
mod fixes;
mod locks;
mod sections;
pub(crate) mod subjects;
pub(crate) mod volatility;

use std::borrow::Cow;
use std::cell::LazyCell;
use std::ops::{ControlFlow, Range};

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{
    visit_expressions, visit_relations, AlterColumnOperation, AlterIndexOperation, AlterTable,
    AlterTableOperation, AlterType, AlterTypeOperation, Assignment, AssignmentTarget,
    BinaryOperator, CascadeOption, CharacterLength, CheckConstraint, ColumnDef, ColumnOption,
    CopySource, CreateTable, DataType, Delete, DetachPartitionMode, ExactNumberInfo, Expr,
    ForValues, ForeignKeyConstraint, FromTable, Ident, InTarget, Insert, Merge, ObjectName,
    ObjectType, OnConflict, OnConflictAction, OnInsert, Query, ReferentialAction,
    RenameTableNameKind, ReplicaIdentity, SetExpr, Statement, TableConstraint, TableFactor,
    TableObject,
};

use crate::analyzer::ast::conjuncts;
use crate::analyzer::{parse_ddl, SqlDialect};
use crate::catalog::{fold, is_key};
use crate::ddl::{self, RowEvents, Statement as Raw};
use facts::Facts;
use fixes::Fixer;
use locks::{Lazy, Locks, Mode, On};
use volatility::Volatility;

pub use crate::finding::Finding;
pub use sections::{up_sections, MigrationTool};
pub use sqlty_rules::Rule;

const SERIAL: [&str; 6] = [
    "smallserial",
    "serial2",
    "serial",
    "serial4",
    "bigserial",
    "serial8",
];

/// The findings of each of `files`, the migrations of the new schema in the order they run,
/// for the statements `baseline` does not have. Down sections ([`up_sections`]) are not read.
pub fn check(baseline: &str, files: &[&str]) -> Vec<Vec<Finding>> {
    let files: Vec<Migration> = files.iter().map(|sql| Migration::new(sql)).collect();
    check_with(baseline, &files, &[])
}

/// A migration file and how it is judged.
#[derive(Clone, Copy)]
pub struct Migration<'a> {
    /// The SQL of the file.
    pub sql: &'a str,
    /// The longest `lock_timeout` it may set, such as `"2s"`: a longer one counts as unset.
    pub lock_timeout_max: Option<&'a str>,
    /// The tool that runs it, when it carries no goose or dbmate marker.
    pub tool: Option<MigrationTool>,
}

impl<'a> Migration<'a> {
    /// `sql` with no `lock_timeout` maximum and no configured tool.
    #[must_use]
    pub fn new(sql: &'a str) -> Self {
        Migration {
            sql,
            lock_timeout_max: None,
            tool: None,
        }
    }
}

/// [`check`] with the settings of each file. `writers` are the queries of the code deployed
/// with the migrations, as `(label, sql)`: a backfill of a column some `INSERT` or `UPDATE`
/// among them does not write is reported, naming the first by label.
pub fn check_with(
    baseline: &str,
    files: &[Migration],
    writers: &[(String, String)],
) -> Vec<Vec<Finding>> {
    let mut model = Model::default();
    for (label, sql) in writers {
        let stmts = crate::analyzer::parse_query(sql, SqlDialect::POSTGRES).unwrap_or_default();
        for write in stmts.iter().filter_map(written) {
            let writer = Writer {
                label: label.clone(),
                inserts: write.inserts,
                columns: write.columns,
            };
            model.writers.entry(write.table).or_default().push(writer);
        }
    }
    for stmt in ddl::statements(&up_sections(baseline), false) {
        model.record_trigger(&stmt);
        model.record_function(&stmt);
        *model.applied.entry(stmt.normalized()).or_default() += 1;
        let parsed = model.parse_if_shaping(&stmt);
        let (parsed, likes) = parsed.unzip();
        let copied = likes.as_ref().is_some_and(|likes| !likes.is_empty());
        model.record_indexes(&stmt, parsed.as_ref());
        let words = stmt.tokens();
        model.unsure |= !doubts::follows(&words);
        model.doubt(&words, parsed.as_ref(), copied);
        if let Some((parsed, likes)) = parsed.zip(likes) {
            model.apply(&parsed, &likes);
        }
    }
    files.iter().map(|file| model.file(file)).collect()
}

#[derive(Default)]
struct Model {
    applied: FxHashMap<String, usize>,
    created: FxHashSet<String>,
    index_tables: FxHashMap<String, String>,
    doubted: FxHashSet<String>,
    unsure: bool,
    tables: FxHashSet<String>,
    types: FxHashMap<String, FxHashMap<String, DataType>>,
    referencing: FxHashSet<String>,
    referenced: FxHashSet<String>,
    referrers: FxHashMap<String, FxHashSet<String>>,
    foreign_keys: FxHashMap<String, Vec<ForeignKey>>,
    checks: FxHashMap<String, Vec<Check>>,
    required: FxHashSet<(String, String)>,
    partition_keys: FxHashMap<String, Vec<String>>,
    defaults: FxHashMap<String, String>,
    temporary: FxHashSet<String>,
    keys: FxHashSet<(String, String)>,
    unprovable: FxHashSet<String>,
    primary_keys: FxHashMap<String, PrimaryKey>,
    key_tables: FxHashMap<String, String>,
    identities: FxHashMap<String, Identity>,
    identity_tables: FxHashMap<String, String>,
    unique_indexes: FxHashMap<String, Vec<String>>,
    defaulted: FxHashSet<(String, String)>,
    row_triggers: FxHashMap<String, RowEvents>,
    writers: FxHashMap<String, Vec<Writer>>,
    functions: FxHashMap<String, Volatility>,
}

struct Writer {
    label: String,
    inserts: bool,
    columns: Option<Vec<String>>,
}

struct Written<'a> {
    table: String,
    inserts: bool,
    columns: Option<Vec<String>>,
    values: Vec<Value<'a>>,
}

enum Value<'a> {
    Expr(&'a Expr),
    Query(&'a Query),
}

struct ForeignKey {
    name: String,
    columns: Vec<String>,
    referenced: String,
    actions: String,
}

struct PrimaryKey {
    name: String,
    columns: Vec<String>,
}

enum Identity {
    Full,
    Index(String),
    Nothing,
}

struct Check {
    name: Option<String>,
    not_null: Option<String>,
    words: Vec<String>,
    valid: bool,
}

struct Timeout {
    value: String,
    span: Range<usize>,
}

#[derive(Default)]
struct Session<'a> {
    max_timeout: Option<&'a str>,
    transaction: bool,
    opened: bool,
    remedy: Option<&'static str>,
    one_query: Option<&'static str>,
    lone_query: bool,
    lock_timeout: Option<Timeout>,
    local_timeout: Option<Timeout>,
    reported_timeout: Option<usize>,
    added_values: FxHashMap<String, Vec<(usize, ObjectName)>>,
    added: usize,
    held: Locks,
    reported_tables: bool,
    reported_backfill: bool,
    dropped_keys: Vec<(String, Finding)>,
}

impl Model {
    fn file(&mut self, file: &Migration) -> Vec<Finding> {
        let up = up_sections(file.sql);
        let sql = &*up;
        let mut sections = sections::sections(file.sql, sql, file.tool)
            .into_iter()
            .peekable();
        let mut found = Vec::new();
        let mut session = Session {
            max_timeout: file.lock_timeout_max,
            ..Session::default()
        };
        let mut dropped_actions = Vec::new();
        let mut normalized = String::new();
        let spanned = ddl::statements(sql, false);
        for (span, stmt) in spanned.filter_map(|s| Some((s.range_in(sql)?, s))) {
            while let Some(section) = sections.next_if(|section| section.start <= span.start) {
                found.extend(session.start(&section));
            }
            let written = stmt.tokens();
            self.unsure |= !doubts::follows(&written);
            if session.track(&written, &span, &mut found) {
                continue;
            }
            stmt.normalize_into(&mut normalized);
            let new = match self.applied.get_mut(&normalized) {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    false
                }
                _ => true,
            };
            self.record_trigger(&stmt);
            self.record_function(&stmt);
            let (parsed, likes) = parse(&stmt).unzip();
            let dropped = dropped_indexes(parsed.as_ref(), &written);
            if new {
                let from = found.len();
                found.extend(dynamic_execute::judge(&stmt, &span));
                found.extend(subjects::judge(&stmt, parsed.as_ref(), sql, &span));
                let mut report = |rule: Rule, message: String| {
                    found.push(Finding {
                        rule,
                        message,
                        span: span.clone(),
                        fix: Vec::new(),
                    });
                };
                if let Some(message) = parsed.as_ref().and_then(|parsed| self.unwritten(parsed)) {
                    report(Rule::BackfillWithoutWriter, message);
                }
                let take = || match &parsed {
                    Some(parsed) => self.locks(parsed),
                    None => self.locks_tokens(&written),
                };
                let locks: Lazy = LazyCell::new(&take);
                let facts = Facts {
                    model: self,
                    parsed: parsed.as_ref(),
                    words: &written,
                    locks: &locks,
                    held: &session.held,
                    transaction: session.transaction,
                    remedy: session.remedy,
                };
                facts.judge(&mut |found| report(found.rule, found.message));
                let refused = session.lone_query && facts.refused();
                let used = written
                    .iter()
                    .copied()
                    .filter_map(|value| Some((value, session.added_values.get(value)?)))
                    .flat_map(|(value, added)| added.iter().map(move |(at, ty)| (*at, value, ty)))
                    .filter(|(_, value, ty)| self.uses_value(&stmt, value, ty))
                    .min_by_key(|(at, ..)| *at)
                    .map(|(at, value, ty)| (at, value.to_string(), ty.clone()));
                if let Some((at, value, ty)) = used {
                    let added = session.added_values.entry(value.clone()).or_default();
                    added.retain(|(added, _)| *added != at);
                    let fix = match session.remedy {
                        Some(_) => "use it in the next migration",
                        None => "`COMMIT` after `ADD VALUE`",
                    };
                    report(
                        Rule::EnumValueInTransaction,
                        format!(
                            "{value} was added to `{ty}` in this transaction: PostgreSQL refuses a new enum value until the transaction that added it commits, so {fix}"
                        ),
                    );
                }
                let waits = self.waits(parsed.as_ref(), &written);
                if waits && session.reported_timeout.is_none() {
                    if let Some(message) = session.missing_timeout(&locks) {
                        report(Rule::MissingLockTimeout, message);
                    }
                }
                if session.transaction {
                    let before = session.held.tables();
                    for lock in locks.all.iter().filter(|lock| lock.on.table().is_some()) {
                        session.held.take(lock.on.clone(), lock.mode);
                    }
                    if before > 0 && session.held.tables() > before && !session.reported_tables {
                        session.reported_tables = true;
                        let (until, per) = match session.remedy {
                            Some(_) => ("the migration ends", "migration"),
                            None => ("`COMMIT`", "transaction"),
                        };
                        report(
                            Rule::MultiTableLock,
                            format!(
                                "{} until {until}: queries of any of them now wait for all of them; change one table per {per}",
                                session.held.describe()
                            ),
                        );
                    }
                }
                if let Some(table) = parsed
                    .as_ref()
                    .and_then(rerun_insert)
                    .filter(|table| !self.created.contains(table))
                {
                    report(
                        Rule::RerunBackfill,
                        format!(
                            "copies rows into `{table}` without `ON CONFLICT`: run again after a timeout or a restart, it fails on the key or adds the rows twice; add `ON CONFLICT (key) DO NOTHING`, or `DO UPDATE ... WHERE` to keep newer rows"
                        ),
                    );
                }
                if let Some((target, selection)) = parsed
                    .as_ref()
                    .and_then(backfilled)
                    .filter(|(target, _)| !self.created.contains(&target.table))
                {
                    let table = target.table.clone();
                    if !selection.is_some_and(|selection| self.batched(&target, selection)) {
                        report(
                            Rule::UnbatchedBackfill,
                            format!(
                                "changes every matching row of `{table}` in one statement: it holds their row locks and grows the WAL until it ends; change them in batches by key, `WHERE id IN (SELECT id ... LIMIT 5000)`"
                            ),
                        );
                    }
                    if session.held.holds(&table) && !session.reported_backfill {
                        session.reported_backfill = true;
                        let (until, fix) = match session.remedy {
                            Some(_) => ("the migration ends", "backfill in the next migration"),
                            None => ("`COMMIT`", "`COMMIT` the schema change first"),
                        };
                        report(
                            Rule::LockedBackfill,
                            format!(
                                "{} until {until}, through the whole backfill: {fix}",
                                session.held.about(&[&table])
                            ),
                        );
                    }
                }
                if let Some(Statement::AlterTable(alter)) = &parsed {
                    if restores_identity(alter) {
                        let table = key(&alter.name);
                        session
                            .dropped_keys
                            .retain(|(dropped, _)| *dropped != table);
                    }
                }
                let lost = parsed
                    .as_ref()
                    .and_then(|parsed| self.loses_identity(parsed))
                    .or_else(|| dropped.iter().find_map(|index| self.identity_of(index)));
                if let Some(table) = lost.filter(|table| !self.created.contains(table)) {
                    let finding = Finding {
                        rule: Rule::DropPrimaryKey,
                        message: format!(
                            "`{table}` is left without a replica identity: if it is published for logical replication, every `UPDATE` and `DELETE` of it fails until it has one; set `REPLICA IDENTITY USING INDEX` on a unique index first, or add the new primary key in the same transaction"
                        ),
                        span: span.clone(),
                        fix: Vec::new(),
                    };
                    if session.transaction {
                        session.dropped_keys.push((table, finding));
                    } else {
                        found.push(finding);
                    }
                }
                if let Some(Statement::AlterType(AlterType {
                    name,
                    operation: AlterTypeOperation::AddValue(add),
                })) = parsed.as_ref().filter(|_| session.transaction)
                {
                    let value = format!("'{}'", add.value.value.replace('\'', "''"));
                    session.added += 1;
                    let added = (session.added, name.clone());
                    session.added_values.entry(value).or_default().push(added);
                }
                let waits = waits && session.waits_too_long(&locks);
                if waits || found.iter().skip(from).any(fixes::is_fixable) {
                    let fixer = Fixer {
                        model: self,
                        sql: file.sql,
                        span: &span,
                        parsed: parsed.as_ref(),
                        refused,
                        lead: stmt.lead(),
                        words: stmt.located(sql),
                    };
                    fixer.fix(&mut session, &mut found, from, waits);
                }
                self.record_indexes(&stmt, parsed.as_ref());
                let created = match &parsed {
                    Some(parsed) => created(parsed),
                    None => created_by_tokens(&written),
                };
                if let Some(created) = created.filter(|c| !self.tables.contains(c)) {
                    if matches!(&parsed, Some(Statement::CreateTable(create)) if create.temporary) {
                        self.temporary.insert(created.clone());
                    }
                    self.created.insert(created);
                }
                session.advise(parsed.as_ref(), found.get_mut(from..).unwrap_or_default());
            }
            if let Some(filled) = parsed.as_ref().and_then(filled) {
                if !self.temporary.contains(&filled) {
                    self.created.remove(&filled);
                }
            }
            for index in &dropped {
                self.drop_index(index);
            }
            if new {
                let copied = likes.as_ref().is_some_and(|likes| !likes.is_empty());
                self.doubt(&written, parsed.as_ref(), copied);
            }
            if let Some(parsed) = &parsed {
                if let Statement::AlterTable(alter) = parsed {
                    for op in &alter.operations {
                        if let AlterTableOperation::RenameTable { table_name } = op {
                            let renamed = renamed_table(&key(&alter.name), table_name);
                            for (table, _) in &mut session.dropped_keys {
                                if *table == key(&alter.name) {
                                    table.clone_from(&renamed);
                                }
                            }
                        }
                    }
                }
                let actions = (new && may_drop_keys(parsed)).then(|| self.delete_actions());
                self.apply(parsed, &likes.unwrap_or_default());
                if let Some(before) = actions {
                    let after = self.delete_actions();
                    let gone: Vec<String> = match parsed {
                        Statement::Drop { names, .. } => names.iter().map(key).collect(),
                        _ => Vec::new(),
                    };
                    let lost = before
                        .into_iter()
                        .filter(|fk| !after.contains(fk) && !gone.contains(&fk.0));
                    dropped_actions.extend(lost.map(|fk| (fk, span.clone())));
                }
            }
        }
        let kept = self.delete_actions();
        found.extend(
            dropped_actions
                .into_iter()
                .filter(|(fk, _)| !kept.contains(fk))
                .map(|((owner, columns, referenced, actions), span)| Finding {
                    rule: Rule::DroppedDeleteAction,
                    message: format!(
                        "drops the foreign key of `{owner}` ({columns}) to `{referenced}` with `{actions}`: changing a row of `{referenced}` no longer changes its rows of `{owner}`; add a key with the same action first, or do it in the application"
                    ),
                    span,
                    fix: Vec::new(),
                }),
        );
        found.extend(session.dropped_keys.into_iter().map(|(_, finding)| finding));
        found.sort_by_key(|finding| finding.span.start);
        found
    }

    fn parse_if_shaping(&self, stmt: &Raw) -> Option<(Statement, Vec<String>)> {
        let tokens = stmt.tokens();
        let shaping = match tokens.as_slice() {
            [create, unique, ..]
                if create.eq_ignore_ascii_case("create")
                    && unique.eq_ignore_ascii_case("unique") =>
            {
                true
            }
            [create, ..] if create.eq_ignore_ascii_case("create") => stmt.is_create_table(),
            [alter, index, ..] if alter.eq_ignore_ascii_case("alter") => {
                index.eq_ignore_ascii_case("table") || index.eq_ignore_ascii_case("index")
            }
            [drop, table, ..] if drop.eq_ignore_ascii_case("drop") => {
                table.eq_ignore_ascii_case("table")
            }
            _ => false,
        };
        if !shaping {
            return None;
        }
        parse(stmt)
    }

    fn apply(&mut self, stmt: &Statement, likes: &[String]) {
        match stmt {
            Statement::CreateTable(create) => {
                let table = key(&create.name);
                self.tables.insert(table.clone());
                let copied: FxHashMap<_, _> = likes
                    .iter()
                    .filter_map(|source| self.types.get(source))
                    .flatten()
                    .map(|(column, ty)| (column.clone(), ty.clone()))
                    .collect();
                let columns = self.types.entry(table.clone()).or_default();
                columns.extend(copied);
                for column in &create.columns {
                    columns.insert(name(&column.name), column.data_type.clone());
                }
                for column in &create.columns {
                    self.require(&table, column);
                }
                for constraint in &create.constraints {
                    self.require_key(&table, constraint);
                    self.record_key(&table, constraint);
                    self.record_primary_key(&table, constraint);
                }
                let inline_key = create.columns.iter().find(|column| {
                    column
                        .options
                        .iter()
                        .any(|option| matches!(option.option, ColumnOption::PrimaryKey(_)))
                });
                if let Some(column) = inline_key {
                    self.record_column_key(&table, column);
                }
                if let Some(by) = &create.partition_by {
                    let by = by.to_string();
                    let parts = by
                        .split_once('(')
                        .and_then(|(_, rest)| rest.rsplit_once(')'))
                        .map_or("", |(parts, _)| parts);
                    let keys: Vec<String> = parts
                        .split(',')
                        .map(|part| fold_token(part.trim()))
                        .collect();
                    let plain = keys.iter().all(|key| {
                        create
                            .columns
                            .iter()
                            .any(|column| name(&column.name) == *key)
                    });
                    if !plain || by.to_lowercase().starts_with("hash") {
                        self.unprovable.insert(table.clone());
                    }
                    self.partition_keys.insert(table.clone(), keys);
                }
                if let (Some(parent), Some(ForValues::Default)) =
                    (&create.partition_of, &create.for_values)
                {
                    self.defaults.insert(key(parent), table.clone());
                }
                let inline = create.columns.iter().flat_map(|column| &column.options);
                let checks =
                    inline
                        .filter_map(|option| match &option.option {
                            ColumnOption::Check(check) => Some(check),
                            _ => None,
                        })
                        .chain(create.constraints.iter().filter_map(
                            |constraint| match constraint {
                                TableConstraint::Check(check) => Some(check),
                                _ => None,
                            },
                        ));
                for check in checks {
                    self.add_check(&table, check, true);
                }
            }
            Statement::AlterTable(alter) => {
                let table = key(&alter.name);
                for op in &alter.operations {
                    if let AlterTableOperation::AddConstraint { constraint, .. } = op {
                        self.record_key(&table, constraint);
                    }
                    self.apply_op(&table, op);
                }
            }
            Statement::AlterIndex {
                name: index,
                operation: AlterIndexOperation::RenameIndex { index_name },
            } => {
                let old = key(index);
                let new = qualify(&old, &last_name(index_name));
                self.rename_index(&old, &new);
            }
            Statement::CreateIndex(index) if index.unique && index.predicate.is_none() => {
                if let Some(index_name) = &index.name {
                    let columns = index
                        .columns
                        .iter()
                        .map(|column| column_name(&column.column.expr))
                        .collect();
                    let qualified = qualify(&key(&index.table_name), &last_name(index_name));
                    self.unique_indexes.insert(qualified, columns);
                }
                if let [column] = index.columns.as_slice() {
                    self.keys
                        .insert((key(&index.table_name), column_name(&column.column.expr)));
                }
            }
            Statement::Drop {
                object_type: ObjectType::Table,
                names,
                ..
            } => {
                let dropped: Vec<String> = names.iter().map(key).collect();
                self.defaults.retain(|parent, default| {
                    !dropped.contains(parent) && !dropped.contains(default)
                });
                for table in &dropped {
                    self.retain_foreign_keys(table, |_| false);
                    for referrer in self.referrers.remove(table).into_iter().flatten() {
                        self.retain_foreign_keys(&referrer, |fk| fk.referenced != *table);
                    }
                }
            }
            _ => {}
        }
        self.referencing.extend(foreign_keys(stmt));
        let owner = match stmt {
            Statement::CreateTable(create) => key(&create.name),
            Statement::AlterTable(alter) => key(&alter.name),
            _ => return,
        };
        for fk in added_foreign_keys(stmt) {
            self.referrers
                .entry(fk.referenced.clone())
                .or_default()
                .insert(owner.clone());
            self.referenced.insert(fk.referenced.clone());
            self.foreign_keys.entry(owner.clone()).or_default().push(fk);
        }
    }

    fn record_function(&mut self, stmt: &Raw) {
        if let Some(created) = stmt.created_function() {
            let volatility = volatility::of_created(&created);
            self.functions
                .insert(unqualified(&created.name), volatility);
        }
    }

    fn record_trigger(&mut self, stmt: &Raw) {
        let Some(trigger) = stmt.before_row_trigger() else {
            return;
        };
        let events = self
            .row_triggers
            .entry(unqualified(&trigger.table))
            .or_default();
        events.insert |= trigger.events.insert;
        events.update |= trigger.events.update;
    }

    fn unwritten(&self, stmt: &Statement) -> Option<String> {
        let write = written(stmt)?;
        let table = &write.table;
        let copies = filled(stmt).is_some_and(|filled| filled == *table);
        let fills = match self.created.contains(table) {
            true => copies,
            false => !copies && backfilled(stmt).is_some(),
        };
        if !fills {
            return None;
        }
        let writers = self.writers.get(table)?;
        let triggers = self.row_triggers.get(table).copied().unwrap_or_default();
        let columns = match write.columns {
            Some(columns) => columns,
            None => {
                let mut columns: Vec<String> = self.types.get(table)?.keys().cloned().collect();
                columns.sort();
                columns
            }
        };
        let values = write.values.iter().map(Some).chain(std::iter::repeat(None));
        columns
            .iter()
            .zip(values)
            .filter(|(column, _)| !self.defaulted.contains(&(table.clone(), (*column).clone())))
            .find_map(|(column, value)| {
                let reads = value.map(read_columns).unwrap_or_default();
                let skips = |writer: &&Writer| {
                    writer.columns.as_ref().is_some_and(|written| !written.contains(column))
                };
                let inserted = |writer: &&Writer| writer.inserts && !triggers.insert && skips(writer);
                if let Some(writer) = writers.iter().find(inserted) {
                    return Some(format!(
                        "fills `{table}.{column}`, which `{}` inserts into `{table}` without: rows it writes after the backfill have no `{column}`; deploy code that writes `{column}` first, then backfill",
                        writer.label
                    ));
                }
                let updates = writers.iter().filter(|writer| !writer.inserts && !triggers.update);
                let (writer, read) = updates.filter(skips).find_map(|writer| {
                    let set = writer.columns.as_ref()?;
                    Some((writer, set.iter().find(|column| reads.contains(*column))?))
                })?;
                Some(format!(
                    "fills `{table}.{column}` from `{read}`, which `{}` updates without `{column}`: rows it changes after the backfill keep the old `{column}`; deploy code that writes `{column}` first, then backfill",
                    writer.label
                ))
            })
    }

    fn delete_actions(&self) -> FxHashSet<(String, String, String, String)> {
        self.foreign_keys
            .iter()
            .flat_map(|(owner, fks)| fks.iter().map(move |fk| (owner, fk)))
            .filter(|(_, fk)| !fk.actions.is_empty())
            .map(|(owner, fk)| {
                let columns = fk.columns.join(", ");
                (
                    owner.clone(),
                    columns,
                    fk.referenced.clone(),
                    fk.actions.clone(),
                )
            })
            .collect()
    }

    fn retain_foreign_keys(&mut self, table: &str, keep: impl Fn(&ForeignKey) -> bool) {
        let Some(fks) = self.foreign_keys.get_mut(table) else {
            return;
        };
        let dropped: Vec<ForeignKey> = fks.extract_if(.., |fk| !keep(fk)).collect();
        for fk in dropped {
            if !fks.iter().any(|kept| kept.referenced == fk.referenced) {
                let referrers = self.referrers.entry(fk.referenced).or_default();
                referrers.remove(table);
            }
        }
    }

    fn rename_foreign_keys(&mut self, old: &str, new: &str) {
        if let Some(referrers) = self.referrers.remove(old) {
            for referrer in &referrers {
                let fks = self.foreign_keys.get_mut(referrer).into_iter().flatten();
                for fk in fks.filter(|fk| fk.referenced == old) {
                    fk.referenced = new.to_string();
                }
            }
            self.referrers.insert(new.to_string(), referrers);
        }
        if let Some(fks) = self.foreign_keys.remove(old) {
            for fk in &fks {
                let referrers = self.referrers.entry(fk.referenced.clone()).or_default();
                referrers.remove(old);
                referrers.insert(new.to_string());
            }
            self.foreign_keys.insert(new.to_string(), fks);
        }
    }

    fn apply_op(&mut self, table: &str, op: &AlterTableOperation) {
        match op {
            AlterTableOperation::AddColumn { column_def, .. } => {
                self.types
                    .entry(table.to_string())
                    .or_default()
                    .insert(name(&column_def.name), column_def.data_type.clone());
                self.require(table, column_def);
                if is_key_column(column_def) {
                    self.record_column_key(table, column_def);
                }
            }
            AlterTableOperation::AlterColumn {
                column_name,
                op: AlterColumnOperation::SetNotNull,
            } => {
                self.required.insert((table.to_string(), name(column_name)));
            }
            AlterTableOperation::AlterColumn {
                column_name,
                op: AlterColumnOperation::DropNotNull,
            } => {
                self.required
                    .remove(&(table.to_string(), name(column_name)));
            }
            AlterTableOperation::AlterColumn {
                column_name,
                op:
                    AlterColumnOperation::SetDefault { .. } | AlterColumnOperation::AddGenerated { .. },
            } => {
                self.defaulted
                    .insert((table.to_string(), name(column_name)));
            }
            AlterTableOperation::AlterColumn {
                column_name,
                op: AlterColumnOperation::DropDefault,
            } => {
                self.defaulted
                    .remove(&(table.to_string(), name(column_name)));
            }
            AlterTableOperation::DetachPartitionOf { partition, .. } => {
                if self.defaults.get(table) == Some(&key(partition)) {
                    self.defaults.remove(table);
                }
            }
            AlterTableOperation::AddConstraint { constraint, .. }
                if matches!(constraint, TableConstraint::PrimaryKey(_)) =>
            {
                self.require_key(table, constraint);
                self.record_primary_key(table, constraint);
            }
            AlterTableOperation::AddConstraint { constraint, .. }
                if matches!(constraint, TableConstraint::PrimaryKeyUsingIndex(_)) =>
            {
                self.record_primary_key(table, constraint);
            }
            AlterTableOperation::ReplicaIdentity { identity } => {
                let identity = match identity {
                    ReplicaIdentity::Full => Identity::Full,
                    ReplicaIdentity::Index(index) => Identity::Index(qualify(table, &name(index))),
                    ReplicaIdentity::Nothing => Identity::Nothing,
                    ReplicaIdentity::Default => {
                        self.forget_identity(table);
                        return;
                    }
                };
                self.set_identity(table, identity);
            }
            AlterTableOperation::DropColumn { column_names, .. } => {
                let dropped = column_names.iter().map(name).collect::<Vec<_>>();
                self.retain_foreign_keys(table, |fk| {
                    !fk.columns.iter().any(|column| dropped.contains(column))
                });
                let keyed = self
                    .primary_keys
                    .get(table)
                    .is_some_and(|key| key.columns.iter().any(|column| dropped.contains(column)));
                if keyed {
                    self.forget_primary_key(table);
                }
                if let Some(Identity::Index(index)) = self.identities.get(table) {
                    let columns = self.index_columns(table, index).unwrap_or_default();
                    if columns.iter().any(|column| dropped.contains(column)) {
                        self.set_identity(table, Identity::Nothing);
                    }
                }
            }
            AlterTableOperation::RenameConstraint { old_name, new_name } => {
                self.rename_index(
                    &qualify(table, &name(old_name)),
                    &qualify(table, &name(new_name)),
                );
            }
            AlterTableOperation::RenameTable { table_name } => {
                let renamed = renamed_table(table, table_name);
                if let Some(primary_key) = self.forget_primary_key(table) {
                    self.set_primary_key(&renamed, primary_key);
                }
                if let Some(identity) = self.forget_identity(table) {
                    self.set_identity(&renamed, identity);
                }
                self.rename_foreign_keys(table, &renamed);
            }
            AlterTableOperation::AttachPartitionOf {
                partition,
                for_values: ForValues::Default,
            } => {
                self.defaults.insert(table.to_string(), key(partition));
            }
            AlterTableOperation::DropConstraint { name: dropped, .. } => {
                let dropped = name(dropped);
                self.retain_foreign_keys(table, |fk| fk.name != dropped);
                self.drop_index(&qualify(table, &dropped));
                if let Some(checks) = self.checks.get_mut(table) {
                    checks.retain(|check| check.name.as_ref() != Some(&dropped));
                }
            }
            AlterTableOperation::AlterColumn {
                column_name,
                op: AlterColumnOperation::SetDataType { data_type, .. },
            } => {
                self.types
                    .entry(table.to_string())
                    .or_default()
                    .insert(name(column_name), data_type.clone());
            }
            AlterTableOperation::AddConstraint {
                constraint: TableConstraint::Check(check),
                not_valid,
            } => self.add_check(table, check, !not_valid),
            AlterTableOperation::ValidateConstraint { name: validated } => {
                let validated = name(validated);
                for check in self.checks.entry(table.to_string()).or_default() {
                    if check.name.as_ref() == Some(&validated) {
                        check.valid = true;
                    }
                }
            }
            _ => {}
        }
    }

    fn uses_value(&self, stmt: &Raw, value: &str, ty: &ObjectName) -> bool {
        let tokens = stmt.tokens();
        if !tokens.contains(&value)
            || tokens
                .iter()
                .take(2)
                .map(|t| t.to_lowercase())
                .eq(["alter", "type"])
        {
            return false;
        }
        let words: Vec<String> = tokens.iter().map(|token| fold_token(token)).collect();
        let ty = key(ty);
        let short = ty.rsplit('.').next().unwrap_or(&ty);
        let typed = |declared: &DataType| {
            let declared = declared.to_string().to_lowercase();
            declared == ty || declared == short
        };
        let columns_of = |table: &str| self.types.get(table).into_iter().flatten();
        let cast = words
            .windows(2)
            .any(|pair| matches!(pair[0].as_str(), "::" | "as") && pair[1] == short);
        let positional = match parse(stmt) {
            Some((
                Statement::Insert(Insert {
                    table: TableObject::TableName(table),
                    columns,
                    ..
                }),
                _,
            )) if columns.is_empty() => {
                columns_of(&key(&table)).any(|(_, declared)| typed(declared))
            }
            _ => false,
        };
        let named: FxHashSet<&String> = words
            .iter()
            .filter(|word| self.tables.contains(*word))
            .collect();
        let said: FxHashSet<&String> = words.iter().collect();
        cast || positional
            || named.is_empty()
            || named.iter().any(|table| {
                columns_of(table).any(|(column, declared)| said.contains(column) && typed(declared))
            })
    }

    fn add_check(&mut self, table: &str, check: &CheckConstraint, valid: bool) {
        self.checks
            .entry(table.to_string())
            .or_default()
            .push(Check {
                name: check.name.as_ref().map(name),
                not_null: is_not_null(&check.expr),
                words: words(&check.expr.to_string()),
                valid,
            });
    }

    fn record_primary_key(&mut self, table: &str, constraint: &TableConstraint) {
        let key = match constraint {
            TableConstraint::PrimaryKey(key) => PrimaryKey {
                name: key
                    .name
                    .as_ref()
                    .map_or_else(|| default_key_name(table), name),
                columns: key
                    .columns
                    .iter()
                    .flat_map(|column| words(&column.column.expr.to_string()))
                    .collect(),
            },
            TableConstraint::PrimaryKeyUsingIndex(key) => PrimaryKey {
                name: name(key.name.as_ref().unwrap_or(&key.index_name)),
                columns: self
                    .unique_indexes
                    .get(&qualify(table, &name(&key.index_name)))
                    .cloned()
                    .unwrap_or_default(),
            },
            _ => return,
        };
        self.set_primary_key(table, key);
    }

    fn record_column_key(&mut self, table: &str, column: &ColumnDef) {
        let named = column
            .options
            .iter()
            .find_map(|option| match option.option {
                ColumnOption::PrimaryKey(_) => Some(option.name.as_ref()),
                _ => None,
            });
        let key = PrimaryKey {
            name: named
                .flatten()
                .map_or_else(|| default_key_name(table), name),
            columns: vec![name(&column.name)],
        };
        self.set_primary_key(table, key);
    }

    fn set_primary_key(&mut self, table: &str, key: PrimaryKey) {
        self.forget_primary_key(table);
        self.key_tables
            .insert(qualify(table, &key.name), table.to_string());
        self.primary_keys.insert(table.to_string(), key);
    }

    fn forget_primary_key(&mut self, table: &str) -> Option<PrimaryKey> {
        let key = self.primary_keys.remove(table)?;
        let name = qualify(table, &key.name);
        if self
            .key_tables
            .get(&name)
            .is_some_and(|owner| owner == table)
        {
            self.key_tables.remove(&name);
        }
        Some(key)
    }

    fn set_identity(&mut self, table: &str, identity: Identity) {
        self.forget_identity(table);
        if let Identity::Index(index) = &identity {
            self.identity_tables
                .insert(index.clone(), table.to_string());
        }
        self.identities.insert(table.to_string(), identity);
    }

    fn forget_identity(&mut self, table: &str) -> Option<Identity> {
        let identity = self.identities.remove(table)?;
        if let Identity::Index(index) = &identity {
            if self
                .identity_tables
                .get(index)
                .is_some_and(|owner| owner == table)
            {
                self.identity_tables.remove(index);
            }
        }
        Some(identity)
    }

    fn index_columns(&self, table: &str, index: &str) -> Option<Vec<String>> {
        self.unique_indexes.get(index).cloned().or_else(|| {
            self.primary_keys
                .get(table)
                .filter(|key| qualify(table, &key.name) == index)
                .map(|key| key.columns.clone())
        })
    }

    fn drop_index(&mut self, index: &str) {
        self.index_tables.remove(index);
        if let Some(table) = self.key_tables.get(index).cloned() {
            self.forget_primary_key(&table);
        }
        self.unique_indexes.remove(index);
        if let Some(table) = self.identity_tables.get(index).cloned() {
            self.set_identity(&table, Identity::Nothing);
        }
    }

    fn rename_index(&mut self, old: &str, new: &str) {
        let renamed = new.rsplit('.').next().unwrap_or(new);
        let owner = self.key_tables.get(old).cloned();
        if let Some((table, mut key)) =
            owner.and_then(|table| Some((table.clone(), self.forget_primary_key(&table)?)))
        {
            key.name = renamed.to_string();
            self.set_primary_key(&table, key);
        }
        if let Some(columns) = self.unique_indexes.remove(old) {
            self.unique_indexes.insert(new.to_string(), columns);
        }
        let table = self.index_tables.remove(old);
        self.index_tables
            .extend(table.map(|table| (new.to_string(), table)));
        if let Some(table) = self.identity_tables.get(old).cloned() {
            self.set_identity(&table, Identity::Index(new.to_string()));
        }
    }

    fn has_identity(&self, table: &str) -> bool {
        match self.identities.get(table) {
            Some(Identity::Full | Identity::Index(_)) => true,
            Some(Identity::Nothing) => false,
            None => self.primary_keys.contains_key(table) || !self.tables.contains(table),
        }
    }

    fn removes_identity(&self, table: &str, op: &AlterTableOperation) -> bool {
        let identity = self.identities.get(table);
        match op {
            AlterTableOperation::DropConstraint { name: dropped, .. } => {
                let dropped = name(dropped);
                match identity {
                    Some(Identity::Index(index)) => *index == qualify(table, &dropped),
                    Some(_) => false,
                    None => match self.primary_keys.get(table) {
                        Some(key) => key.name == dropped,
                        None => !self.tables.contains(table) && dropped == default_key_name(table),
                    },
                }
            }
            AlterTableOperation::DropColumn { column_names, .. } => {
                let columns = match identity {
                    Some(Identity::Index(index)) => self.index_columns(table, index),
                    Some(_) => None,
                    None => self.primary_keys.get(table).map(|key| key.columns.clone()),
                };
                let columns = columns.unwrap_or_default();
                column_names
                    .iter()
                    .any(|column| columns.contains(&name(column)))
            }
            AlterTableOperation::ReplicaIdentity {
                identity: ReplicaIdentity::Nothing,
            } => self.has_identity(table),
            AlterTableOperation::ReplicaIdentity {
                identity: ReplicaIdentity::Default,
            } => {
                identity.is_some()
                    && !self.primary_keys.contains_key(table)
                    && self.tables.contains(table)
            }
            _ => false,
        }
    }

    fn loses_identity(&self, stmt: &Statement) -> Option<String> {
        let Statement::AlterTable(alter) = stmt else {
            return None;
        };
        let table = key(&alter.name);
        let mut lost = false;
        for op in &alter.operations {
            if restores_identity_op(op) {
                lost = false;
            } else if self.removes_identity(&table, op) {
                lost = true;
            }
        }
        lost.then_some(table)
    }

    fn identity_of(&self, index: &str) -> Option<String> {
        self.identity_tables.get(index).cloned()
    }

    fn require(&mut self, table: &str, column: &ColumnDef) {
        let filled = SERIAL.contains(&column.data_type.to_string().to_lowercase().as_str())
            || column.options.iter().any(|option| {
                matches!(
                    option.option,
                    ColumnOption::Default(_) | ColumnOption::Generated { .. }
                )
            });
        if filled {
            self.defaulted
                .insert((table.to_string(), name(&column.name)));
        }
        let required = column.options.iter().any(|option| {
            matches!(
                option.option,
                ColumnOption::NotNull | ColumnOption::PrimaryKey(_)
            )
        });
        if required {
            self.required
                .insert((table.to_string(), name(&column.name)));
        }
        if column.options.iter().any(is_key) {
            self.keys.insert((table.to_string(), name(&column.name)));
        }
    }

    fn record_key(&mut self, table: &str, constraint: &TableConstraint) {
        let columns = match constraint {
            TableConstraint::PrimaryKey(key) => &key.columns,
            TableConstraint::Unique(key) => &key.columns,
            _ => return,
        };
        if let [column] = columns.as_slice() {
            self.keys
                .insert((table.to_string(), column_name(&column.column.expr)));
        }
    }

    fn batched(&self, target: &Backfill, selection: &Expr) -> bool {
        let table = target.table.as_str();
        let short = table.rsplit('.').next().unwrap_or(table);
        let keyed = |column: &Expr| match column {
            Expr::Identifier(column) => self.keys.contains(&(table.to_string(), name(column))),
            Expr::CompoundIdentifier(parts) => {
                let mut parts = parts.iter().rev().map(name);
                let (column, qualifier) = (parts.next(), parts.next());
                qualifier.is_some_and(|qualifier| {
                    qualifier == short || target.alias.as_ref() == Some(&qualifier)
                }) && column.is_some_and(|column| self.keys.contains(&(table.to_string(), column)))
            }
            _ => false,
        };
        let literal = |value: &Expr| matches!(value, Expr::Value(_));
        conjuncts(selection).into_iter().any(|expr| match expr {
            Expr::Between { negated: false, .. } => true,
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } => (keyed(left) && literal(right)) || (keyed(right) && literal(left)),
            Expr::In {
                expr,
                target: InTarget::List(list),
                negated: false,
                ..
            } => keyed(expr) && list.iter().all(literal),
            Expr::In {
                target: InTarget::Subquery(query),
                negated: false,
                ..
            } => query.limit_clause.is_some(),
            _ => false,
        })
    }

    fn locks(&self, stmt: &Statement) -> Locks {
        let mut taken = Vec::new();
        match stmt {
            Statement::AlterTable(alter) => {
                self.alter_locks(&key(&alter.name), &alter.operations, &mut taken);
                for referenced in referenced_tables(stmt) {
                    taken.push((On::Table(referenced), Mode::ShareRowExclusive));
                }
            }
            Statement::CreateTable(create) => {
                for referenced in referenced_tables(stmt) {
                    taken.push((On::Table(referenced), Mode::ShareRowExclusive));
                }
                let default = create
                    .partition_of
                    .as_ref()
                    .and_then(|parent| self.defaults.get(&key(parent)));
                if let Some(default) = default {
                    taken.push((On::Table(default.clone()), Mode::AccessExclusive));
                }
            }
            Statement::Truncate(truncate) => {
                let mut tables: Vec<String> = truncate
                    .table_names
                    .iter()
                    .map(|target| key(&target.name))
                    .collect();
                if truncate.cascade == Some(CascadeOption::Cascade) {
                    self.cascade(&mut tables);
                }
                for truncated in tables {
                    taken.push((On::Table(truncated), Mode::AccessExclusive));
                }
            }
            Statement::Lock(lock) => {
                for target in &lock.tables {
                    if let Some(mode) = Mode::of(lock.lock_mode.as_ref()) {
                        taken.push((On::Table(key(&target.name)), mode));
                    }
                }
            }
            Statement::Drop {
                object_type: ObjectType::Table,
                names,
                cascade,
                ..
            } => {
                let dropped: Vec<String> = names.iter().map(key).collect();
                let referenced = dropped
                    .iter()
                    .filter_map(|table| self.foreign_keys.get(table))
                    .flatten()
                    .map(|fk| fk.referenced.clone());
                let referrers = dropped
                    .iter()
                    .filter(|_| *cascade)
                    .filter_map(|table| self.referrers.get(table))
                    .flatten()
                    .cloned();
                let tables: Vec<String> =
                    referenced.chain(referrers).chain(dropped.clone()).collect();
                for dropped in tables {
                    taken.push((On::Table(dropped), Mode::AccessExclusive));
                }
            }
            Statement::CreateIndex(index) if !index.concurrently => {
                taken.push((On::Table(key(&index.table_name)), Mode::Share));
            }
            Statement::Drop {
                object_type: ObjectType::Index,
                names,
                ..
            } => {
                for index in names.iter().map(key) {
                    let on = match self.index_tables.get(&index) {
                        Some(owner) => On::Table(owner.clone()),
                        None => On::TableOf(index),
                    };
                    taken.push((on, Mode::AccessExclusive));
                }
            }
            Statement::RefreshMaterializedView(refresh) if !refresh.concurrently => {
                taken.push((On::Table(key(&refresh.name)), Mode::AccessExclusive));
            }
            Statement::Vacuum(vacuum) if vacuum.full => match &vacuum.table_name {
                Some(name) => taken.push((On::Table(key(name)), Mode::AccessExclusive)),
                None => taken.push((On::Every, Mode::AccessExclusive)),
            },
            _ => {}
        }
        self.without_created(taken)
    }

    fn cascade(&self, tables: &mut Vec<String>) {
        let mut seen: FxHashSet<String> = tables.iter().cloned().collect();
        let mut at = 0;
        while let Some(table) = tables.get(at) {
            let referrers = self.referrers.get(table).into_iter().flatten();
            let mut new: Vec<String> = referrers
                .filter(|table| seen.insert((*table).clone()))
                .cloned()
                .collect();
            new.sort_unstable();
            tables.extend(new);
            at += 1;
        }
    }

    fn alter_locks(
        &self,
        altered: &str,
        operations: &[AlterTableOperation],
        taken: &mut Vec<(On, Mode)>,
    ) {
        for op in operations {
            match op {
                op if keeps_writes(op) => {}
                AlterTableOperation::AttachPartitionOf { partition, .. } => {
                    taken.push((On::Table(key(partition)), Mode::AccessExclusive));
                    if let Some(default) = self.defaults.get(altered) {
                        taken.push((On::Table(default.clone()), Mode::AccessExclusive));
                    }
                }
                AlterTableOperation::DetachPartitionOf { partition, .. } => {
                    taken.push((On::Table(altered.to_string()), Mode::AccessExclusive));
                    taken.push((On::Table(key(partition)), Mode::AccessExclusive));
                }
                op => taken.push((On::Table(altered.to_string()), op_mode(op))),
            }
            for referenced in self.dropped_references(altered, op) {
                taken.push((On::Table(referenced), Mode::AccessExclusive));
            }
        }
    }

    fn without_created(&self, taken: Vec<(On, Mode)>) -> Locks {
        let mut locks = Locks::default();
        for (on, mode) in taken {
            if !on.table().is_some_and(|table| self.created.contains(table)) {
                locks.take(on, mode);
            }
        }
        locks
    }

    fn referenced_by(&self, table: &str, constraint: &str) -> Option<&str> {
        let fks = self.foreign_keys.get(table)?;
        let fk = fks.iter().find(|fk| fk.name == constraint)?;
        Some(&fk.referenced)
    }

    fn dropped_references(&self, table: &str, op: &AlterTableOperation) -> Vec<String> {
        let fks = self.foreign_keys.get(table).into_iter().flatten();
        let dropped = |fk: &&ForeignKey| match op {
            AlterTableOperation::DropColumn { column_names, .. } => column_names
                .iter()
                .any(|column| fk.columns.contains(&name(column))),
            AlterTableOperation::DropConstraint { name: dropped, .. } => fk.name == name(dropped),
            _ => false,
        };
        fks.filter(dropped)
            .map(|fk| fk.referenced.clone())
            .collect()
    }

    fn locks_tokens(&self, words: &[&str]) -> Locks {
        let (command, rest) = words.split_first().unwrap_or((&"", &[]));
        let exclusive = |on: On| vec![(on, Mode::AccessExclusive)];
        let named = |name: String| match name.is_empty() {
            true => exclusive(On::Every),
            false => exclusive(On::Table(name)),
        };
        let taken = match command.to_ascii_lowercase().as_str() {
            "create" => create_index(words)
                .filter(|index| !index.concurrently)
                .map(|index| (On::Table(index.table), Mode::Share))
                .into_iter()
                .collect(),
            "reindex" => {
                let (options, rest) = split_options(rest);
                let name = token_name(rest.get(1..).unwrap_or_default(), &["concurrently"], &[]);
                match rest.first().map(|kind| kind.to_lowercase()).as_deref() {
                    _ if reindexes_concurrently(options, rest) => Vec::new(),
                    Some("table") => exclusive(On::Indexes(name)),
                    Some("index") => {
                        let owner = self.index_tables.get(&name).cloned();
                        exclusive(On::Index(name, owner))
                    }
                    Some("schema") => exclusive(On::IndexesIn(Some(name))),
                    Some("system") => exclusive(On::IndexesIn(Some("pg_catalog".to_string()))),
                    _ => exclusive(On::IndexesIn(None)),
                }
            }
            "cluster" => named(cluster_table(rest)),
            "repack" => named(repack(rest).1.unwrap_or_default()),
            "vacuum" => {
                let (options, rest) = split_options(rest);
                match vacuum_full(options, rest) {
                    (true, tables) if tables.is_empty() => exclusive(On::Every),
                    (true, tables) => tables
                        .into_iter()
                        .map(|table| (On::Table(table), Mode::AccessExclusive))
                        .collect(),
                    (false, _) => Vec::new(),
                }
            }
            "alter" if sets_tablespace(rest) => named(set_tablespace_table(words)),
            _ => Vec::new(),
        };
        self.without_created(taken)
    }

    fn require_key(&mut self, table: &str, constraint: &TableConstraint) {
        if let TableConstraint::PrimaryKey(key) = constraint {
            for column in &key.columns {
                for word in words(&column.column.expr.to_string()) {
                    self.required.insert((table.to_string(), word));
                }
            }
        }
    }

    fn is_required(&self, table: &str, column: &str) -> bool {
        self.required
            .contains(&(table.to_string(), column.to_string()))
            || self.proves_not_null(table, column)
    }

    fn proves_bounds(&self, partition: &str, parent: &str) -> bool {
        let keys = self
            .partition_keys
            .get(parent)
            .filter(|keys| !keys.is_empty());
        self.bounds_checks(partition, parent)
            .any(|check| match keys {
                Some(keys) => keys.iter().all(|key| self.is_required(partition, key)),
                None => check
                    .words
                    .iter()
                    .any(|word| self.is_required(partition, word)),
            })
    }

    fn bounds_checks<'a>(&'a self, table: &str, parent: &str) -> impl Iterator<Item = &'a Check> {
        let keys = self
            .partition_keys
            .get(parent)
            .filter(|keys| !keys.is_empty());
        let provable = !self.unprovable.contains(parent);
        self.checks
            .get(table)
            .into_iter()
            .flatten()
            .filter(move |check| provable && check.valid && check.not_null.is_none())
            .filter(move |check| {
                keys.is_none_or(|keys| {
                    keys.iter()
                        .any(|key| check.words.contains(&key.to_lowercase()))
                })
            })
    }

    fn unproven_default(&self, parent: &str) -> Option<&str> {
        let default = self.defaults.get(parent)?;
        let proven =
            self.created.contains(default) || self.bounds_checks(default, parent).next().is_some();
        (!proven).then_some(default)
    }

    fn proves_not_null(&self, table: &str, column: &str) -> bool {
        self.checks.get(table).is_some_and(|checks| {
            checks
                .iter()
                .any(|check| check.valid && check.not_null.as_deref() == Some(column))
        })
    }

    fn may_reference(&self, table: &str) -> bool {
        self.referencing.contains(table) || !self.tables.contains(table)
    }

    fn may_be_referenced(&self, name: &ObjectName) -> bool {
        let table = key(name);
        self.referenced.contains(&table) || !self.tables.contains(&table)
    }

    fn record_indexes(&mut self, stmt: &Raw, parsed: Option<&Statement>) {
        let indexes = match parsed {
            Some(Statement::CreateIndex(index)) => index
                .name
                .iter()
                .map(|name| (key(name), key(&index.table_name)))
                .collect(),
            Some(Statement::CreateTable(create)) => implicit_indexes(create)
                .into_iter()
                .map(|name| (name, key(&create.name)))
                .collect(),
            Some(Statement::AlterTable(alter)) => {
                let table = last_name(&alter.name);
                alter
                    .operations
                    .iter()
                    .flat_map(|op| match op {
                        AlterTableOperation::AddConstraint { constraint, .. } => {
                            constraint_index(&table, constraint).into_iter().collect()
                        }
                        AlterTableOperation::AddColumn { column_def, .. } => {
                            column_indexes(&table, column_def)
                        }
                        _ => Vec::new(),
                    })
                    .map(|name| (name, key(&alter.name)))
                    .collect()
            }
            Some(_) => Vec::new(),
            None => create_index(&stmt.tokens())
                .and_then(|index| Some((index.name?, index.table)))
                .into_iter()
                .collect(),
        };
        for (name, table) in indexes {
            let again = self
                .index_tables
                .insert(qualify(&table, &name), table.clone());
            if again.is_some() {
                self.doubted.insert(table);
            }
        }
    }

    fn is_new(&self, name: &ObjectName) -> bool {
        self.created.contains(&key(name))
    }

    fn waits(&self, parsed: Option<&Statement>, words: &[&str]) -> bool {
        let new = |name| self.is_new(name);
        match parsed {
            None => {
                !(words
                    .first()
                    .is_some_and(|word| word.eq_ignore_ascii_case("vacuum"))
                    && is_option_on(
                        split_options(words.get(1..).unwrap_or_default()).0,
                        "skip_locked",
                    ))
            }
            Some(Statement::CreateTable(_)) => false,
            Some(Statement::AlterTable(alter)) => {
                !new(&alter.name) && !alter.operations.iter().all(keeps_writes)
            }
            Some(Statement::Truncate(truncate)) => {
                !truncate.table_names.iter().all(|target| new(&target.name))
            }
            Some(Statement::Lock(lock)) => !lock.tables.iter().all(|target| new(&target.name)),
            Some(Statement::Drop { names, .. }) => !names.iter().all(new),
            Some(_) => true,
        }
    }
}

const CONTROL: [&str; 10] = [
    "begin",
    "start",
    "rollback",
    "release",
    "savepoint",
    "commit",
    "end",
    "abort",
    "reset",
    "set",
];

fn is_one_of(word: Option<&&str>, known: &[&str]) -> bool {
    word.is_some_and(|word| known.iter().any(|known| word.eq_ignore_ascii_case(known)))
}

impl Session<'_> {
    fn lower_timeout(&mut self) {
        let max = self.max_timeout.map(|max| Timeout {
            value: max.to_string(),
            span: 0..0,
        });
        match self.local_timeout.is_some() {
            true => self.local_timeout = max,
            false => self.lock_timeout = max,
        }
    }

    fn waits_too_long(&self, locks: &Lazy) -> bool {
        self.max_timeout.is_some() && self.missing_timeout(locks).is_some()
    }

    fn missing_timeout(&self, locks: &Lazy) -> Option<String> {
        let message = match self.local_timeout.as_ref().or(self.lock_timeout.as_ref()) {
            None => "and without `SET lock_timeout` first".to_string(),
            Some(Timeout { value: set, .. }) => {
                let max = self.max_timeout?;
                (lock_timeout_ms(set)? > lock_timeout_ms(max)?).then(|| {
                    format!("and with `lock_timeout` {set}, above the configured maximum of {max}")
                })?
            }
        };
        (!locks.is_empty()).then(|| {
            format!(
                "{}, {message}, the queries it blocks wait behind it while it waits for the lock",
                locks.describe()
            )
        })
    }

    fn advise(&self, parsed: Option<&Statement>, found: &mut [Finding]) {
        if !self.transaction || matches!(parsed, Some(Statement::RefreshMaterializedView(_))) {
            return;
        }
        let advice = match self.remedy {
            Some(remedy) => format!(", but {remedy}"),
            None => "; `CONCURRENTLY` needs a migration without a transaction".to_string(),
        };
        for finding in found
            .iter_mut()
            .filter(|finding| finding.rule == Rule::MissingConcurrently)
        {
            finding.message.push_str(&advice);
        }
    }

    fn start(&mut self, section: &sections::Section) -> Vec<Finding> {
        let one_query = section.remedy.filter(|_| section.one_query);
        self.lone_query = section.lone_query;
        if section.sent_together && self.opened {
            self.remedy = self.remedy.filter(|_| self.remedy != self.one_query);
            self.one_query = one_query;
            return Vec::new();
        }
        let dropped = self.end();
        self.transaction = section.transaction;
        self.opened = section.transaction && !section.one_query;
        self.remedy = section.remedy;
        self.one_query = one_query;
        dropped
    }

    fn end(&mut self) -> Vec<Finding> {
        self.opened = false;
        (self.transaction, self.remedy) = (self.one_query.is_some(), self.one_query);
        self.local_timeout = None;
        self.added_values.clear();
        self.held.clear();
        (self.reported_tables, self.reported_backfill) = (false, false);
        self.dropped_keys
            .drain(..)
            .map(|(_, finding)| finding)
            .collect()
    }

    fn track(&mut self, words: &[&str], span: &Range<usize>, found: &mut Vec<Finding>) -> bool {
        if !is_one_of(words.first(), &CONTROL) {
            return false;
        }
        let lower: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
        let lower: Vec<&str> = lower.iter().map(String::as_str).collect();
        match lower.as_slice() {
            ["begin", ..] | ["start", "transaction", ..] => {
                (self.transaction, self.opened) = (true, true);
            }
            ["rollback", "to", ..] | ["release" | "savepoint", ..] => {}
            ["rollback" | "abort", ..] => drop(self.end()),
            ["commit" | "end", ..] => found.extend(self.end()),
            ["reset", "lock_timeout" | "all"] => {
                (self.lock_timeout, self.local_timeout) = (None, None);
            }
            ["set", "local", "lock_timeout", _, value] => self.local_timeout = timeout(value, span),
            ["set", "session", "lock_timeout", _, value] | ["set", "lock_timeout", _, value] => {
                (self.lock_timeout, self.local_timeout) = (timeout(value, span), None);
            }
            _ => return false,
        }
        true
    }
}

fn keeps_storage(old: &DataType, new: &DataType) -> bool {
    if old == new {
        return true;
    }
    match (Storage::of(old), Storage::of(new)) {
        (Some(Storage::Varchar(old)), Some(Storage::Varchar(new)))
        | (Some(Storage::Varbit(old)), Some(Storage::Varbit(new))) => {
            widens(old, new, |old, new| new >= old)
        }
        (Some(Storage::Numeric(old)), Some(Storage::Numeric(new))) => {
            widens(old, new, |(p, s), (q, t)| s == t && q >= p)
        }
        (Some(Storage::Cidr), Some(Storage::Inet)) => true,
        (Some(Storage::Integer(old)), Some(Storage::Integer(new))) => old == new,
        _ => false,
    }
}

fn keeps_value<'a>(expr: &'a Expr, column: &str, old: &'a DataType) -> Option<&'a DataType> {
    match expr {
        Expr::Nested(inner) => keeps_value(inner, column, old),
        Expr::Identifier(ident) => (name(ident) == column).then_some(old),
        Expr::CompoundIdentifier(idents) => idents
            .last()
            .filter(|ident| name(ident) == column)
            .map(|_| old),
        Expr::Cast {
            expr, data_type, ..
        } => keeps_value(expr, column, old)
            .filter(|ty| keeps_storage(ty, data_type))
            .map(|_| data_type),
        _ => None,
    }
}

fn widens<T>(old: Option<T>, new: Option<T>, admits: impl FnOnce(T, T) -> bool) -> bool {
    new.is_none_or(|new| old.is_some_and(|old| admits(old, new)))
}

enum Storage {
    Varchar(Option<u64>),
    Varbit(Option<u64>),
    Numeric(Option<(u64, u64)>),
    Cidr,
    Inet,
    Integer(u8),
}

impl Storage {
    fn of(ty: &DataType) -> Option<Storage> {
        Some(match ty {
            DataType::Text => Storage::Varchar(None),
            DataType::Varchar(length) | DataType::CharacterVarying(length) => {
                Storage::Varchar(match length {
                    None => None,
                    Some(CharacterLength::IntegerLength { length, unit: None }) => Some(*length),
                    Some(_) => return None,
                })
            }
            DataType::VarBit(length) | DataType::BitVarying(length) => Storage::Varbit(*length),
            DataType::SmallInt(_) | DataType::Int2(_) => Storage::Integer(2),
            DataType::Int(_) | DataType::Integer(_) | DataType::Int4(_) => Storage::Integer(4),
            DataType::BigInt(_) | DataType::Int8(_) => Storage::Integer(8),
            DataType::Numeric(info) | DataType::Decimal(info) => Storage::Numeric(match *info {
                ExactNumberInfo::None => None,
                ExactNumberInfo::Precision(p) => Some((p, 0)),
                ExactNumberInfo::PrecisionAndScale(p, s) => Some((p, u64::try_from(s).ok()?)),
            }),
            DataType::Custom(name, modifiers) if modifiers.is_empty() => {
                match name.to_string().to_lowercase().as_str() {
                    "text" => Storage::Varchar(None),
                    "cidr" => Storage::Cidr,
                    "inet" => Storage::Inet,
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
}

fn is_not_null(expr: &Expr) -> Option<String> {
    match expr {
        Expr::IsNotNull(inner) => match inner.as_ref() {
            Expr::Identifier(ident) => Some(name(ident)),
            _ => None,
        },
        Expr::Nested(inner) => is_not_null(inner),
        _ => None,
    }
}

fn parse(stmt: &Raw) -> Option<(Statement, Vec<String>)> {
    let (sql, likes) = stmt
        .is_create_table()
        .then(|| stmt.without_like(false))
        .flatten()
        .map_or_else(
            || (stmt.sql(), Vec::new()),
            |(sql, likes)| (Cow::Owned(sql), likes),
        );
    let parsed = parse_ddl(&sql, SqlDialect::POSTGRES)?.into_iter().next()?;
    let likes = likes.iter().map(|(_, parts)| unqualified(parts)).collect();
    Some((parsed, likes))
}

fn created(stmt: &Statement) -> Option<String> {
    match stmt {
        Statement::CreateTable(create)
            if create.query.is_none() || create.with_data.is_some_and(|with| !with.data) =>
        {
            Some(key(&create.name))
        }
        Statement::CreateView(view) if view.materialized => Some(key(&view.name)),
        Statement::CreateIndex(index) => index.name.as_ref().map(key),
        _ => None,
    }
}

fn filled(stmt: &Statement) -> Option<String> {
    match stmt {
        Statement::Query(query) => match &*query.body {
            SetExpr::Insert(insert) => filled(insert),
            _ => None,
        },
        Statement::Merge(Merge {
            table: TableFactor::Table { name, .. },
            ..
        }) => Some(key(name)),
        Statement::Insert(Insert {
            table: TableObject::TableName(table),
            source: Some(source),
            ..
        }) if !matches!(*source.body, SetExpr::Values(_)) => Some(key(table)),
        Statement::Copy {
            source: CopySource::Table { table_name, .. },
            to: false,
            ..
        } => Some(key(table_name)),
        _ => None,
    }
}

fn written(stmt: &Statement) -> Option<Written<'_>> {
    match stmt {
        Statement::Query(query) => match &*query.body {
            SetExpr::Insert(stmt) | SetExpr::Update(stmt) => written(stmt),
            _ => None,
        },
        Statement::Insert(Insert {
            table: TableObject::TableName(table),
            columns,
            source,
            on,
            ..
        }) => {
            let table = key(table);
            if columns.is_empty() {
                let values = source.iter().map(|source| Value::Query(source)).collect();
                return Some(Written {
                    table,
                    inserts: true,
                    columns: None,
                    values,
                });
            }
            let mut written: Vec<String> = columns.iter().map(last_name).collect();
            let values = source.iter().map(|source| Value::Query(source));
            let values = values.cycle().take(written.len()).collect();
            if let Some(OnInsert::OnConflict(OnConflict {
                action: OnConflictAction::DoUpdate(update),
                ..
            })) = on
            {
                written.extend(assigned(&update.assignments).0);
            }
            Some(Written {
                table,
                inserts: true,
                columns: Some(written),
                values,
            })
        }
        Statement::Update(update) => match &update.table.relation {
            TableFactor::Table { name: table, .. } => {
                let (columns, values) = assigned(&update.assignments);
                let table = key(table);
                Some(Written {
                    table,
                    inserts: false,
                    columns: Some(columns),
                    values,
                })
            }
            _ => None,
        },
        Statement::Merge(Merge {
            table: TableFactor::Table { name: table, .. },
            ..
        }) => Some(Written {
            table: key(table),
            inserts: true,
            columns: None,
            values: Vec::new(),
        }),
        _ => None,
    }
}

fn assigned(assignments: &[Assignment]) -> (Vec<String>, Vec<Value<'_>>) {
    let mut columns = Vec::new();
    let mut values = Vec::new();
    for assignment in assignments {
        let targets = match &assignment.target {
            AssignmentTarget::ColumnName(column) => std::slice::from_ref(column),
            AssignmentTarget::Tuple(columns) => columns.as_slice(),
        };
        for target in targets {
            columns.push(last_name(target));
            values.push(Value::Expr(&assignment.value));
        }
    }
    (columns, values)
}

fn read_columns(value: &Value<'_>) -> FxHashSet<String> {
    let mut found = FxHashSet::default();
    let mut read = |expr: &Expr| {
        match expr {
            Expr::Identifier(ident) => {
                found.insert(name(ident));
            }
            Expr::CompoundIdentifier(parts) => {
                found.extend(parts.last().map(name));
            }
            _ => {}
        }
        ControlFlow::<()>::Continue(())
    };
    let _ = match value {
        Value::Expr(expr) => visit_expressions(*expr, &mut read),
        Value::Query(query) => visit_expressions(*query, &mut read),
    };
    found
}

fn rerun_insert(stmt: &Statement) -> Option<String> {
    let insert = match stmt {
        Statement::Query(query) => match &*query.body {
            SetExpr::Insert(insert) => return rerun_insert(insert),
            _ => return None,
        },
        Statement::Insert(insert) => insert,
        _ => return None,
    };
    let Insert {
        table: TableObject::TableName(table),
        source: Some(source),
        on: None,
        ignore: false,
        ..
    } = insert
    else {
        return None;
    };
    if matches!(*source.body, SetExpr::Values(_)) {
        return None;
    }
    let table = key(table);
    let reads_target = visit_relations(source, |relation| {
        if key(relation) == table {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    reads_target.is_continue().then_some(table)
}

fn sets_tablespace(words: &[&str]) -> bool {
    let starts = |words: &[&str], known: [&str; 2]| {
        words.len() >= 2
            && words
                .iter()
                .zip(known)
                .all(|(word, known)| word.eq_ignore_ascii_case(known))
    };
    let (table, rest) = words.split_first().unwrap_or((&"", &[]));
    table.eq_ignore_ascii_case("table")
        && !starts(rest, ["all", "in"])
        && rest
            .windows(2)
            .any(|pair| starts(pair, ["set", "tablespace"]))
}

fn may_drop_keys(stmt: &Statement) -> bool {
    let adds = |op: &AlterTableOperation| {
        matches!(
            op,
            AlterTableOperation::AddColumn { .. }
                | AlterTableOperation::AddConstraint { .. }
                | AlterTableOperation::AlterColumn { .. }
        )
    };
    match stmt {
        Statement::AlterTable(alter) => !alter.operations.iter().all(adds),
        Statement::Drop { object_type, .. } => *object_type == ObjectType::Table,
        _ => false,
    }
}

fn keeps_writes(op: &AlterTableOperation) -> bool {
    match op {
        AlterTableOperation::SetOptionsParens { options } => options.iter().all(|option| {
            let option = option.to_string().to_lowercase();
            let parameter = option.split('=').next().unwrap_or_default().trim();
            parameter == "fillfactor"
                || parameter == "parallel_workers"
                || parameter.starts_with("autovacuum_")
                || parameter.starts_with("toast")
        }),
        _ => matches!(
            op,
            AlterTableOperation::ValidateConstraint { .. }
                | AlterTableOperation::DetachPartitionOf {
                    mode: Some(DetachPartitionMode::Concurrently),
                    ..
                }
        ),
    }
}

fn column_name(expr: &Expr) -> String {
    match expr {
        Expr::Identifier(ident) => name(ident),
        _ => expr.to_string().to_lowercase(),
    }
}

fn op_mode(op: &AlterTableOperation) -> Mode {
    match op {
        AlterTableOperation::AddConstraint {
            constraint: TableConstraint::ForeignKey(_),
            ..
        }
        | AlterTableOperation::DisableTrigger { .. }
        | AlterTableOperation::EnableTrigger { .. }
        | AlterTableOperation::EnableAlwaysTrigger { .. }
        | AlterTableOperation::EnableReplicaTrigger { .. } => Mode::ShareRowExclusive,
        _ => Mode::AccessExclusive,
    }
}

struct Backfill {
    table: String,
    alias: Option<String>,
}

fn backfilled(stmt: &Statement) -> Option<(Backfill, Option<&Expr>)> {
    let (relation, selection) = match stmt {
        Statement::Query(query) => {
            return match &*query.body {
                SetExpr::Update(stmt) | SetExpr::Delete(stmt) => backfilled(stmt),
                _ => None,
            };
        }
        Statement::Update(update) => (&update.table.relation, &update.selection),
        Statement::Delete(Delete {
            from: FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from),
            selection,
            ..
        }) => (&from.first()?.relation, selection),
        _ => return None,
    };
    match relation {
        TableFactor::Table {
            name: table, alias, ..
        } => {
            let target = Backfill {
                table: key(table),
                alias: alias.as_ref().map(|alias| name(&alias.name)),
            };
            Some((target, selection.as_ref()))
        }
        _ => None,
    }
}

fn foreign_keys(stmt: &Statement) -> Vec<String> {
    let mut tables = referenced_tables(stmt);
    match stmt {
        Statement::CreateTable(create) if !tables.is_empty() => tables.push(key(&create.name)),
        Statement::AlterTable(alter) if !tables.is_empty() => tables.push(key(&alter.name)),
        _ => {}
    }
    tables
}

fn referenced_tables(stmt: &Statement) -> Vec<String> {
    added_foreign_keys(stmt)
        .into_iter()
        .map(|fk| fk.referenced)
        .collect()
}

fn added_foreign_keys(stmt: &Statement) -> Vec<ForeignKey> {
    let none: (&[ColumnDef], &[TableConstraint]) = (&[], &[]);
    let (owner, (columns, constraints), operations) = match stmt {
        Statement::CreateTable(create) => {
            let defined = (create.columns.as_slice(), create.constraints.as_slice());
            (&create.name, defined, &[][..])
        }
        Statement::AlterTable(alter) => (&alter.name, none, alter.operations.as_slice()),
        _ => return Vec::new(),
    };
    let foreign_key =
        |name: Option<&Ident>, columns: Vec<String>, fk: &ForeignKeyConstraint| ForeignKey {
            name: name.map_or_else(
                || format!("{}_{}_fkey", last_name(owner), columns.join("_")),
                self::name,
            ),
            columns,
            referenced: key(&fk.foreign_table),
            actions: [("DELETE", fk.on_delete), ("UPDATE", fk.on_update)]
                .into_iter()
                .filter_map(|(event, action)| match action? {
                    ReferentialAction::NoAction | ReferentialAction::Restrict => None,
                    action => Some(format!("ON {event} {action}")),
                })
                .collect::<Vec<_>>()
                .join(" "),
        };
    let added = operations.iter().filter_map(|op| match op {
        AlterTableOperation::AddColumn { column_def, .. } => Some(column_def),
        _ => None,
    });
    let constrained = operations.iter().filter_map(|op| match op {
        AlterTableOperation::AddConstraint { constraint, .. } => Some(constraint),
        _ => None,
    });
    let constraints = constraints.iter().chain(constrained);
    let inline = columns
        .iter()
        .chain(added)
        .flat_map(|column| column.options.iter().map(move |option| (column, option)));
    inline
        .filter_map(|(column, option)| match &option.option {
            ColumnOption::ForeignKey(fk) => Some(foreign_key(
                option.name.as_ref().or(fk.name.as_ref()),
                vec![name(&column.name)],
                fk,
            )),
            _ => None,
        })
        .chain(
            constraints
                .into_iter()
                .filter_map(|constraint| match constraint {
                    TableConstraint::ForeignKey(fk) => Some(foreign_key(
                        fk.name.as_ref(),
                        fk.columns.iter().map(name).collect(),
                        fk,
                    )),
                    _ => None,
                }),
        )
        .collect()
}

fn is_key_column(column: &ColumnDef) -> bool {
    column
        .options
        .iter()
        .any(|option| matches!(option.option, ColumnOption::PrimaryKey(_)))
}

fn qualify(table: &str, name: &str) -> String {
    match table.rsplit_once('.') {
        Some((schema, _)) => format!("{schema}.{name}"),
        None => name.to_string(),
    }
}

fn renamed_table(table: &str, renamed: &RenameTableNameKind) -> String {
    let (RenameTableNameKind::As(renamed) | RenameTableNameKind::To(renamed)) = renamed;
    match renamed.0.as_slice() {
        [_] => qualify(table, &key(renamed)),
        _ => key(renamed),
    }
}

fn drop_index(parsed: Option<&Statement>) -> &[ObjectName] {
    match parsed {
        Some(Statement::Drop {
            object_type: ObjectType::Index,
            names,
            ..
        }) => names,
        _ => &[],
    }
}

fn dropped_indexes(parsed: Option<&Statement>, tokens: &[&str]) -> Vec<String> {
    match parsed {
        Some(_) => drop_index(parsed).iter().map(key).collect(),
        None => match tokens {
            [drop, index, rest @ ..]
                if drop.eq_ignore_ascii_case("drop") && index.eq_ignore_ascii_case("index") =>
            {
                let names: String = rest
                    .iter()
                    .skip_while(|token| is_one_of(Some(token), &["concurrently", "if", "exists"]))
                    .take_while(|token| !is_one_of(Some(token), &["cascade", "restrict", ";"]))
                    .map(|token| token.trim_matches('"').to_lowercase())
                    .collect();
                names
                    .split(',')
                    .filter(|name| !name.is_empty())
                    .map(|name| name.strip_prefix("public.").unwrap_or(name).to_string())
                    .collect()
            }
            _ => Vec::new(),
        },
    }
}

fn default_key_name(table: &str) -> String {
    let table = table.rsplit('.').next().unwrap_or(table);
    let mut end = table.len().min(58);
    while !table.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}_pkey", &table[..end])
}

fn restores_identity(alter: &AlterTable) -> bool {
    alter.operations.iter().any(restores_identity_op)
}

fn restores_identity_op(op: &AlterTableOperation) -> bool {
    match op {
        AlterTableOperation::AddColumn { column_def, .. } => is_key_column(column_def),
        AlterTableOperation::AddConstraint {
            constraint: TableConstraint::PrimaryKey(_) | TableConstraint::PrimaryKeyUsingIndex(_),
            ..
        } => true,
        AlterTableOperation::ReplicaIdentity { identity } => {
            matches!(identity, ReplicaIdentity::Full | ReplicaIdentity::Index(_))
        }
        _ => false,
    }
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn token_name(tokens: &[&str], skip: &[&str], ends: &[&str]) -> String {
    let table: String = tokens
        .iter()
        .skip_while(|t| skip.iter().any(|word| t.eq_ignore_ascii_case(word)))
        .take_while(|t| !ends.iter().any(|end| t.eq_ignore_ascii_case(end)))
        .map(|t| fold_token(t))
        .collect();
    match table.strip_prefix("public.") {
        Some(rest) => rest.to_string(),
        None => table,
    }
}

struct NewIndex {
    name: Option<String>,
    table: String,
    concurrently: bool,
    if_not_exists: bool,
}

fn create_index(tokens: &[&str]) -> Option<NewIndex> {
    let mut rest = tokens;
    let mut take = |word: &str| match rest.split_first() {
        Some((first, after)) if first.eq_ignore_ascii_case(word) => {
            rest = after;
            true
        }
        _ => false,
    };
    if !take("create") || !(take("index") || take("unique") && take("index")) {
        return None;
    }
    let concurrently = take("concurrently");
    let if_not_exists = take("if") && take("not") && take("exists");
    let on = rest.iter().position(|t| t.eq_ignore_ascii_case("on"))?;
    let table = token_name(&rest[on + 1..], &["only"], &["using", "("]);
    Some(NewIndex {
        name: (on > 0).then(|| token_name(&rest[..on], &[], &[])),
        concurrently,
        if_not_exists,
        table: Some(table).filter(|table| !table.is_empty())?,
    })
}

fn created_by_tokens(tokens: &[&str]) -> Option<String> {
    match tokens {
        [create, materialized, view, rest @ ..]
            if create.eq_ignore_ascii_case("create")
                && materialized.eq_ignore_ascii_case("materialized")
                && view.eq_ignore_ascii_case("view") =>
        {
            let ends = ["as", "(", "using", "with", "tablespace"];
            Some(token_name(rest, &["if", "not", "exists"], &ends)).filter(|name| !name.is_empty())
        }
        _ => create_index(tokens).and_then(|index| index.name),
    }
}

fn implicit_indexes(create: &CreateTable) -> Vec<String> {
    let table = last_name(&create.name);
    let mut found: Vec<String> = create
        .columns
        .iter()
        .flat_map(|column| column_indexes(&table, column))
        .collect();
    found.extend(
        create
            .constraints
            .iter()
            .filter_map(|constraint| constraint_index(&table, constraint)),
    );
    found
}

fn index_name(constraint: Option<&Ident>, default: String) -> Option<String> {
    constraint
        .map(name)
        .or((default.len() <= 63).then_some(default))
}

fn column_indexes(table: &str, column: &ColumnDef) -> Vec<String> {
    column
        .options
        .iter()
        .filter_map(|option| match &option.option {
            ColumnOption::PrimaryKey(pk) => index_name(
                option.name.as_ref().or(pk.name.as_ref()),
                default_key_name(table),
            ),
            ColumnOption::Unique(unique) => index_name(
                option.name.as_ref().or(unique.name.as_ref()),
                format!("{table}_{}_key", name(&column.name)),
            ),
            _ => None,
        })
        .collect()
}

fn constraint_index(table: &str, constraint: &TableConstraint) -> Option<String> {
    match constraint {
        TableConstraint::PrimaryKey(pk) => index_name(pk.name.as_ref(), default_key_name(table)),
        TableConstraint::Unique(unique) => match &unique.name {
            Some(constraint) => Some(name(constraint)),
            None => {
                let columns = unique
                    .columns
                    .iter()
                    .map(|column| match &column.column.expr {
                        Expr::Identifier(ident) => Some(name(ident)),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?;
                index_name(None, format!("{table}_{}_key", columns.join("_")))
            }
        },
        _ => None,
    }
}

fn reindexes_concurrently(options: &[&str], rest: &[&str]) -> bool {
    rest.iter().any(|t| t.eq_ignore_ascii_case("concurrently"))
        || is_option_on(options, "concurrently")
}

fn vacuum_full(options: &[&str], rest: &[&str]) -> (bool, Vec<String>) {
    let legacy = rest.iter().take_while(|t| is_vacuum_word(t)).count();
    let full = rest[..legacy]
        .iter()
        .any(|t| t.eq_ignore_ascii_case("full"))
        || is_option_on(options, "full");
    (full, vacuum_tables(&rest[legacy..]))
}

fn set_tablespace_table(tokens: &[&str]) -> String {
    let skip = ["if", "exists", "only"];
    let ends = ["set", "add", "alter", "drop", "rename", "owner", ","];
    token_name(tokens.get(2..).unwrap_or_default(), &skip, &ends)
}

fn split_options<'a>(tokens: &'a [&'a str]) -> (&'a [&'a str], &'a [&'a str]) {
    match (tokens.first(), tokens.iter().position(|t| *t == ")")) {
        (Some(&"("), Some(close)) => (&tokens[1..close], &tokens[close + 1..]),
        _ => (&[], tokens),
    }
}

fn is_option_on(options: &[&str], name: &str) -> bool {
    options.iter().enumerate().any(|(at, option)| {
        option.eq_ignore_ascii_case(name) && !options.get(at + 1).is_some_and(|value| is_off(value))
    })
}

fn is_off(value: &str) -> bool {
    is_one_of(
        Some(&value.trim_matches(['\'', '"'])),
        &["false", "off", "0"],
    )
}

fn is_vacuum_word(token: &str) -> bool {
    ["full", "freeze", "verbose", "analyze", "analyse"]
        .iter()
        .any(|word| token.eq_ignore_ascii_case(word))
}

fn vacuum_tables(tokens: &[&str]) -> Vec<String> {
    let (mut names, mut current, mut depth) = (Vec::new(), Vec::new(), 0_usize);
    for token in tokens {
        match *token {
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            "," if depth == 0 => names.push(token_name(&std::mem::take(&mut current), &[], &[])),
            _ if depth == 0 => current.push(*token),
            _ => {}
        }
    }
    if !current.is_empty() {
        names.push(token_name(&current, &[], &[]));
    }
    names
}

fn repack(tokens: &[&str]) -> (bool, Option<String>) {
    let (options, rest) = split_options(tokens);
    let table = token_name(rest, &[], &["using", "("]);
    (
        is_option_on(options, "concurrently"),
        (!table.is_empty()).then_some(table),
    )
}

fn cluster_table(tokens: &[&str]) -> String {
    let (_, rest) = split_options(tokens);
    match rest.iter().position(|t| t.eq_ignore_ascii_case("on")) {
        Some(on) => token_name(&rest[on + 1..], &[], &[]),
        None => token_name(rest, &["verbose"], &["using"]),
    }
}

fn fold_token(token: &str) -> String {
    match token.strip_prefix('"') {
        Some(quoted) => quoted.trim_end_matches('"').to_string(),
        None => token.to_lowercase(),
    }
}

fn key(name: &ObjectName) -> String {
    if let [only] = name.0.as_slice() {
        return only.as_ident().map(self::name).unwrap_or_default();
    }
    let parts = name.0.iter().filter_map(|part| part.as_ident());
    unqualified(&parts.map(self::name).collect::<Vec<_>>())
}

fn unqualified(parts: &[String]) -> String {
    match parts {
        [schema, rest @ ..] if schema == "public" && !rest.is_empty() => rest.join("."),
        _ => parts.join("."),
    }
}

fn last_name(object: &ObjectName) -> String {
    let key = key(object);
    key.rsplit('.').next().unwrap_or(&key).to_string()
}

fn name(ident: &Ident) -> String {
    fold(ident, SqlDialect::POSTGRES)
}

fn timeout(value: &str, set: &Range<usize>) -> Option<Timeout> {
    let span = set.end.saturating_sub(value.len())..set.end;
    let value = value.trim_matches('\'').to_string();
    let off = value == "default" || lock_timeout_ms(&value) == Some(0.0);
    (!off).then_some(Timeout { value, span })
}

/// The milliseconds of a `lock_timeout` value as PostgreSQL reads it: a number of `us`, `ms`,
/// `s`, `min`, `h` or `d`, milliseconds without a unit; `None` for anything else. Units are
/// lowercase, as PostgreSQL takes them.
///
/// Example:
///
/// ```
/// use sqlty_sql::migrations::lock_timeout_ms;
///
/// assert_eq!(lock_timeout_ms("1.5s"), Some(1500.0));
/// assert_eq!(lock_timeout_ms("2000"), Some(2000.0));
/// assert_eq!(lock_timeout_ms("soon"), None);
/// ```
pub fn lock_timeout_ms(value: &str) -> Option<f64> {
    let value = value.trim();
    let number = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let scale = match &value[number.len()..] {
        "us" => 1e-3,
        "" | "ms" => 1.0,
        "s" => 1e3,
        "min" => 60e3,
        "h" => 3600e3,
        "d" => 86400e3,
        _ => return None,
    };
    let number: f64 = number.trim().parse().ok()?;
    (number.is_finite() && number >= 0.0).then_some(number * scale)
}
