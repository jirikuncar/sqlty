use std::collections::{BTreeMap, BTreeSet};
use std::ops::{ControlFlow, Range};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{
    AccessExpr, AlterTable, AlterType, CreateAggregate, CreateFunction, CreateTable, CreateView,
    DataType, Expr, ForeignKeyConstraint, Ident, ObjectName, Statement, Visit, Visitor,
};

use crate::analyzer::ast::strip;
use crate::analyzer::{typed, SqlDialect};
use crate::column::{Column, MAX_COLUMNS};
use crate::ddl::{self, InsteadOf, Like, RowEvents, RowTrigger};
use crate::values::{self, Reliance, Value, ValueSet};

use super::columns::{proves, RawColumn};
use super::dependents::{ChildRows, DroppedKeys, LostKeys};
use super::losses::Losses;
use super::names::{fold, key_of, lookup_key, parts, schema_for_new};
use super::policies;
use super::readers::{Reader, StaleType, TypeReaders};
use super::view_writes::ViewKind;
use super::{Catalog, ForeignKey, Index, Policy, SkippedObject, TypeOverrides};

#[derive(Clone, Default, PartialEq)]
pub(super) struct RawTable {
    pub(super) columns: Vec<RawColumn>,
    pub(super) parents: Vec<String>,
    pub(super) partition: bool,
    pub(super) own_checks: bool,
    pub(super) child_rows: Option<Arc<ChildRows>>,
    pub(super) unknown: bool,
    pub(super) nonnull_groups: Vec<Vec<String>>,
    pub(super) checks: Vec<Expr>,
    pub(super) named_checks: Option<Box<NamedChecks>>,
    pub(super) row_triggers: Vec<(String, RowEvents)>,
    pub(super) foreign_keys: Vec<RawForeignKey>,
    pub(super) not_null: Vec<NotNullConstraint>,
    pub(super) unique: Vec<RawUnique>,
    pub(super) unread_keys: bool,
    pub(super) indexes: Vec<RawIndex>,
    pub(super) row_security: bool,
    pub(super) force_row_security: bool,
    pub(super) row_security_at: Range<usize>,
    pub(super) policies: Vec<Policy>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct NamedCheck {
    pub(super) name: Arc<str>,
    pub(super) proof: Option<Box<Expr>>,
    pub(super) reads: FxHashSet<String>,
}

#[derive(Clone, Default)]
pub(super) struct NamedChecks {
    pub(super) checks: Vec<Arc<NamedCheck>>,
    pub(super) unsure: bool,
    taken: FxHashSet<Arc<str>>,
    next_suffix: FxHashMap<String, usize>,
}

impl RawForeignKey {
    pub(super) fn is_named(&self, name: &str, bare: &str) -> bool {
        match &self.name {
            Some(own) => own == name,
            None => *name == format!("{bare}_{}_fkey", self.key.columns.join("_")),
        }
    }
}

impl RawTable {
    pub(super) fn inherits_column(&self, name: &str) -> bool {
        let mut columns = self.columns.iter();
        columns.any(|column| column.inherited && column.name == name)
    }

    pub(super) fn null_in_children(&self, column: &str) -> bool {
        (self.child_rows.as_ref()).is_some_and(|rows| rows.nullable.contains(column))
    }

    pub(super) fn proven_keys(&self) -> Vec<ForeignKey> {
        let inherited = (self.child_rows.as_ref()).is_none_or(|rows| !rows.unkeyed);
        let proven = |fk: &&RawForeignKey| inherited && fk.immediate && fk.validated;
        let proven = self.foreign_keys.iter().filter(proven);
        proven.map(|fk| fk.key.clone()).collect()
    }

    pub(super) fn has_column(&self, name: &str) -> bool {
        self.columns.iter().any(|column| column.name == name)
    }

    pub(super) fn names_checks(&self) -> bool {
        (self.named_checks.as_ref()).is_some_and(|named| !named.unsure)
    }
}

impl PartialEq for NamedChecks {
    fn eq(&self, other: &Self) -> bool {
        self.checks == other.checks && self.unsure == other.unsure
    }
}

impl NamedChecks {
    pub(super) fn new(unsure: bool) -> Self {
        NamedChecks {
            unsure,
            ..NamedChecks::default()
        }
    }

    fn free_name(&mut self, base: String) -> String {
        let suffixed = |n: usize| match n {
            0 => base.clone(),
            n => format!("{base}{n}"),
        };
        let mut n = self.next_suffix.get(&base).copied().unwrap_or(0);
        while self.taken.contains(suffixed(n).as_str()) {
            n += 1;
        }
        let name = suffixed(n);
        self.next_suffix.insert(base, n + 1);
        name
    }

    fn add(&mut self, check: NamedCheck) {
        self.taken.insert(Arc::clone(&check.name));
        self.checks.push(Arc::new(check));
    }

    pub(super) fn drop_where(
        &mut self,
        dropped: impl Fn(&NamedCheck) -> bool,
    ) -> Vec<Arc<NamedCheck>> {
        let (dropped, kept): (Vec<_>, _) = self.checks.drain(..).partition(|check| dropped(check));
        self.checks = kept;
        for check in &dropped {
            self.taken.remove(&check.name);
            self.next_suffix.clear();
        }
        dropped
    }

    pub(super) fn remove(&mut self, name: &str) -> Vec<Arc<NamedCheck>> {
        let every = self.unsure;
        self.drop_where(|check| every || *check.name == *name)
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct RawUnique {
    pub(super) name: Option<String>,
    pub(super) columns: Vec<String>,
}

#[derive(Clone, PartialEq)]
pub(super) struct RawIndex {
    pub(super) name: Option<String>,
    pub(super) predicate: Vec<String>,
    pub(super) index: Index,
}

#[derive(Clone, PartialEq)]
pub(super) struct NotNullConstraint {
    pub(super) name: String,
    pub(super) column: String,
    pub(super) valid: bool,
    pub(super) inherit: bool,
}

#[derive(Clone, PartialEq)]
pub(super) struct RawForeignKey {
    pub(super) name: Option<String>,
    pub(super) number: u32,
    pub(super) key: ForeignKey,
    pub(super) immediate: bool,
    pub(super) validated: bool,
    pub(super) waiting: Option<Box<(Vec<String>, Vec<String>)>>,
}

#[derive(Clone)]
pub(super) enum Rel {
    Table(Arc<RawTable>),
    View(Vec<Column>),
}

impl Rel {
    pub(super) fn view_mut(&mut self) -> Option<&mut Vec<Column>> {
        match self {
            Rel::Table(_) => None,
            Rel::View(columns) => Some(columns),
        }
    }

    pub(super) fn width(&self) -> usize {
        match self {
            Rel::Table(table) => table.columns.len(),
            Rel::View(columns) => columns.len(),
        }
    }

    pub(super) fn table(&self) -> Option<&RawTable> {
        match self {
            Rel::Table(table) => Some(table),
            Rel::View(_) => None,
        }
    }
}

#[derive(Clone)]
pub(super) enum TypeDef {
    Domain(DataType, Option<Vec<Value>>, bool),
    Enum(Vec<String>),
    Composite(Vec<(String, DataType)>),
    Unknown,
}

#[derive(Clone)]
pub(super) struct RawFunction {
    pub(super) args: Vec<DataType>,
    pub(super) required: usize,
    pub(super) variadic: bool,
    pub(super) returns: RawReturn,
    pub(super) strict: bool,
    pub(super) aggregate: bool,
}

#[derive(Clone, Default)]
pub(super) struct RawOverloads {
    in_order: BTreeMap<usize, Box<RawFunction>>,
    by_signature: FxHashMap<Box<str>, usize>,
}

impl RawOverloads {
    pub(super) fn add(&mut self, signature: Box<str>, function: RawFunction) {
        let last = self.in_order.last_key_value();
        let at = last.map_or(0, |(last, _)| last + 1);
        if let Some(replaced) = self.by_signature.insert(signature, at) {
            self.in_order.remove(&replaced);
        }
        self.in_order.insert(at, Box::new(function));
    }

    pub(super) fn remove(&mut self, signature: &str) {
        if let Some(at) = self.by_signature.remove(signature) {
            self.in_order.remove(&at);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.in_order.is_empty()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &RawFunction> {
        self.in_order.values().map(|function| &**function)
    }
}

#[derive(Clone)]
pub(super) enum RawReturn {
    Scalar(DataType),
    SetOf(DataType),
    Rows(Vec<(String, DataType)>),
}

#[derive(Clone)]
pub(super) enum OpKind {
    Table(Box<CreateTable>, Vec<Like>),
    View(Box<CreateView>, bool),
    Domain(ObjectName, DataType, Option<Vec<Value>>, bool),
    Type(ObjectName, TypeDef),
    AlterTable(Box<AlterTable>),
    NotNull(Vec<String>, ddl::NotNull),
    Unenforce(Vec<String>, String),
    AlterType(AlterType),
    AlterComposite(Box<AlterTable>),
    Drop(Box<Statement>),
    Function(Box<CreateFunction>),
    Aggregate(Box<CreateAggregate>),
    RowTrigger(RowTrigger),
    InsteadOf(InsteadOf),
    UniqueIndex(Vec<String>, RawUnique),
    UnreadKey(Vec<String>),
    Index(Vec<String>, RawIndex),
    RenameIndex(Vec<String>, String),
    DropTrigger(Vec<String>, Option<Vec<String>>),
    Extension(String, Option<String>),
    Policy(Vec<String>, Box<policies::Change>),
    Taint(Taint, Vec<String>),
    Comment(Commented, Option<Box<str>>),
}

#[derive(Clone, Copy)]
pub(super) enum Taint {
    Relation,
    Type,
    Function,
}

#[derive(Clone)]
pub(super) enum Commented {
    Relation(Vec<String>),
    Column(Vec<String>, String),
}

#[derive(Clone, Default)]
pub(super) struct Defined {
    pub(super) at: Range<usize>,
    pub(super) comments: Option<Box<Described>>,
}

#[derive(Clone, Default)]
pub(super) struct Described {
    pub(super) relation: Option<Box<str>>,
    pub(super) view_columns: Vec<(String, Box<str>)>,
}

#[derive(Clone)]
pub(super) struct Op {
    pub(super) path: Arc<Vec<String>>,
    pub(super) kind: OpKind,
    pub(super) size: usize,
    pub(super) at: Range<usize>,
}

pub(super) enum AlterFail {
    Missing,
    Unsupported,
}

pub(crate) type ViewTyper = fn(&Catalog, SqlDialect, &CreateView) -> Vec<Column>;

#[derive(Clone)]
pub(super) struct Loader {
    pub(super) dialect: SqlDialect,
    pub(super) view_typer: ViewTyper,
    pub(super) builtin: Option<&'static Loader>,
    pub(super) postgres: bool,
    pub(super) relations: FxHashMap<String, Rel>,
    pub(super) types: FxHashMap<String, TypeDef>,
    pub(super) enum_labels: FxHashMap<String, FxHashSet<String>>,
    pub(super) functions: FxHashMap<String, RawOverloads>,
    pub(super) unknown_functions: FxHashSet<String>,
    pub(super) extensions: FxHashMap<String, String>,
    pub(super) search_path: Vec<String>,
    pub(super) cache: Option<Catalog>,
    pub(super) stale_functions: FxHashSet<String>,
    pub(super) stale_relations: FxHashMap<String, usize>,
    pub(super) stale_types: BTreeMap<String, StaleType>,
    pub(super) outdated: FxHashMap<Reader, BTreeSet<String>>,
    pub(super) type_aliases: FxHashMap<String, String>,
    pub(super) skipped: Vec<SkippedObject>,
    pub(super) overrides: Arc<TypeOverrides>,
    pub(super) returned_by: BTreeMap<String, BTreeSet<String>>,
    pub(super) readers: TypeReaders,
    pub(super) children: BTreeMap<String, BTreeSet<String>>,
    pub(super) dropped_keys: DroppedKeys,
    pub(super) dependents: BTreeSet<String>,
    pub(super) held: usize,
    pub(super) numbered: u32,
    pub(super) allowance: usize,
    pub(super) written: usize,
    pub(super) at: Range<usize>,
    pub(super) defined: FxHashMap<String, Defined>,
    pub(super) views: FxHashMap<String, ViewKind>,
    pub(super) losses: Losses,
    pub(super) instead: FxHashMap<String, Vec<InsteadOf>>,
}

pub(super) const MAX_SCHEMA_COLUMNS: usize = 1 << 21;

pub(super) const LARGE_ENUM: usize = 64;

pub(super) const MAX_RETRIED: usize = 1 << 24;

pub(super) const MAX_WRITTEN: usize = 1 << 22;

impl Loader {
    pub(super) fn new(dialect: SqlDialect, view_typer: ViewTyper) -> Self {
        Loader {
            dialect,
            view_typer,
            builtin: None,
            postgres: matches!(dialect, SqlDialect::Postgres(_)),
            relations: FxHashMap::default(),
            types: FxHashMap::default(),
            enum_labels: FxHashMap::default(),
            functions: FxHashMap::default(),
            unknown_functions: FxHashSet::default(),
            extensions: FxHashMap::default(),
            search_path: vec!["public".to_string()],
            cache: None,
            stale_functions: FxHashSet::default(),
            stale_relations: FxHashMap::default(),
            stale_types: BTreeMap::default(),
            outdated: FxHashMap::default(),
            skipped: Vec::new(),
            type_aliases: FxHashMap::default(),
            returned_by: BTreeMap::default(),
            overrides: Arc::default(),
            readers: TypeReaders::default(),
            children: BTreeMap::default(),
            dropped_keys: DroppedKeys::default(),
            dependents: BTreeSet::default(),
            held: 0,
            numbered: 0,
            allowance: 0,
            written: 0,
            at: 0..0,
            defined: FxHashMap::default(),
            views: FxHashMap::default(),
            losses: Losses::default(),
            instead: FxHashMap::default(),
        }
    }

    pub(super) fn fork(&'static self) -> Self {
        Loader {
            dialect: self.dialect,
            view_typer: self.view_typer,
            builtin: Some(self),
            postgres: self.postgres,
            relations: self.relations.clone(),
            types: self.types.clone(),
            enum_labels: FxHashMap::default(),
            functions: self.functions.clone(),
            unknown_functions: self.unknown_functions.clone(),
            extensions: self.extensions.clone(),
            search_path: self.search_path.clone(),
            cache: None,
            stale_functions: self.stale_functions.clone(),
            stale_relations: FxHashMap::default(),
            stale_types: BTreeMap::default(),
            outdated: FxHashMap::default(),
            type_aliases: self.type_aliases.clone(),
            skipped: self.skipped.clone(),
            overrides: Arc::clone(&self.overrides),
            returned_by: self.returned_by.clone(),
            readers: TypeReaders::default(),
            children: self.children.clone(),
            dropped_keys: DroppedKeys::default(),
            dependents: BTreeSet::default(),
            held: self.held,
            numbered: self.numbered,
            allowance: self.allowance,
            written: 0,
            at: 0..0,
            defined: FxHashMap::default(),
            views: self.views.clone(),
            losses: Losses::default(),
            instead: self.instead.clone(),
        }
    }

    pub(super) fn new_key(&self, name: &ObjectName, path: &[String]) -> String {
        let parts = parts(name, self.dialect);
        match parts.as_slice() {
            [_, _, ..] if self.postgres => key_of(&parts, self.dialect),
            _ => (parts.last()).map_or_else(String::new, |last| {
                format!("{}.{last}", self.default_schema(path))
            }),
        }
    }

    pub(super) fn default_schema<'a>(&self, path: &'a [String]) -> &'a str {
        if self.postgres {
            schema_for_new(path)
        } else {
            "public"
        }
    }

    pub(super) fn lookup<T>(
        &self,
        map: &FxHashMap<String, T>,
        parts: &[String],
        path: &[String],
    ) -> Option<String> {
        if parts.is_empty() {
            return None;
        }
        lookup_key(map, path, &key_of(parts, self.dialect)).map(str::to_string)
    }

    pub(super) fn table_key(&self, parts: &[String], path: &[String]) -> Option<String> {
        self.table_of(parts, path).map(|(key, _)| key)
    }

    pub(super) fn table_of(
        &self,
        parts: &[String],
        path: &[String],
    ) -> Option<(String, &RawTable)> {
        let key = self.lookup(&self.relations, parts, path)?;
        let table = self.relations.get(&key)?.table()?;
        Some((key, table))
    }

    pub(super) fn foreign_key(
        &self,
        fk: &ForeignKeyConstraint,
        columns: &[Ident],
        key: &str,
        table: &RawTable,
        path: &[String],
        validated: bool,
    ) -> RawForeignKey {
        let parts = parts(&fk.foreign_table, self.dialect);
        let found = if self.new_key(&fk.foreign_table, path) == key {
            Some((key.to_string(), table))
        } else {
            self.table_of(&parts, path)
        };
        let referred: Vec<String> = fk
            .referred_columns
            .iter()
            .map(|ident| fold(ident, self.dialect))
            .collect();
        let (target, referred, waiting) = match found {
            Some((target, columns_of)) if referred.is_empty() => {
                (target, primary_key(columns_of), None)
            }
            Some((target, _)) => (target, referred, None),
            None => (
                String::new(),
                referred,
                Some(Box::new((parts, path.to_vec()))),
            ),
        };
        let characteristics = fk.characteristics.as_ref();
        RawForeignKey {
            name: fk.name.as_ref().map(|name| fold(name, self.dialect)),
            number: self.numbered,
            key: ForeignKey {
                columns: columns
                    .iter()
                    .map(|ident| fold(ident, self.dialect))
                    .collect(),
                table: target,
                referred,
            },
            immediate: characteristics.and_then(|c| c.deferrable) != Some(true)
                && characteristics.and_then(|c| c.enforced) != Some(false),
            validated,
            waiting,
        }
    }

    pub(super) fn move_relation(&mut self, from: &str, to: &str) {
        self.outdate_readers(from);
        let at = self.stamp();
        self.lose_keys(at, from, &LostKeys::Every);
        self.move_view(from, to);
        move_entry(&mut self.views, from, to);
        move_entry(&mut self.instead, from, to);
        self.losses.moved.insert(to.to_string(), from.to_string());
        let moved = self.defined.remove(from).map(|mut defined| {
            defined.at = self.at.clone();
            defined
        });
        self.defined
            .extend(moved.map(|defined| (to.to_string(), defined)));
        let moved = self.relations.remove(from);
        for table in moved.iter().filter_map(Rel::table) {
            self.leave_parents(from, &table.parents);
            self.index(to, table);
        }
        self.outdate(Reader::Relation(to.to_string()));
        let replaced = moved.and_then(|moved| self.relations.insert(to.to_string(), moved));
        self.held = self
            .held
            .saturating_sub(replaced.map_or(0, |rel| rel.width()));
        for child in self.children.remove(from).into_iter().flatten() {
            self.change_table(child, |table| {
                for parent in table.parents.iter_mut().filter(|parent| *parent == from) {
                    *parent = to.to_string();
                }
            });
        }
    }

    fn index(&mut self, key: &str, table: &RawTable) {
        self.readers.table(key, table, self.dialect);
        let depends = !table.parents.is_empty() || !table.foreign_keys.is_empty();
        if self.postgres && depends && !self.dependents.contains(key) {
            self.dependents.insert(key.to_string());
        }
        for parent in &table.parents {
            let children = self.children.entry(parent.clone()).or_default();
            if !children.contains(key) {
                children.insert(key.to_string());
            }
        }
    }

    pub(super) fn leave_parents(&mut self, child: &str, parents: &[String]) {
        for parent in parents {
            let childless = self.children.get_mut(parent).is_some_and(|children| {
                children.remove(child);
                children.is_empty()
            });
            if childless {
                self.children.remove(parent);
            }
        }
    }

    pub(super) fn descendants(&self, key: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut seen: FxHashSet<&str> = FxHashSet::from_iter([key]);
        let mut queue = vec![key];
        while let Some(parent) = queue.pop() {
            for child in self.children.get(parent).into_iter().flatten() {
                let table = self.relations.get(child).and_then(Rel::table);
                let inherits = table.is_some_and(|table| table.parents.iter().any(|p| p == parent));
                if inherits && seen.insert(child) {
                    found.push(child.clone());
                    queue.push(child);
                }
            }
        }
        found
    }

    pub(super) fn change_table(&mut self, key: String, change: impl FnOnce(&mut RawTable)) {
        let rel = self.relations.get_mut(&key);
        let Some(Rel::Table(table)) = rel else { return };
        let mut table = std::mem::take(table);
        self.held = self.held.saturating_sub(table.columns.len());
        change(Arc::make_mut(&mut table));
        self.set_relation(key, Some(Rel::Table(table)));
    }

    pub(super) fn forget_view_values(&mut self, lost: Option<&FxHashSet<u32>>) {
        if lost.is_some_and(FxHashSet::is_empty) {
            return;
        }
        self.cache = None;
        for columns in self.relations.values_mut().filter_map(Rel::view_mut) {
            for column in columns {
                let relies = |set: &ValueSet| set.relies.is_on(lost);
                if let Some(set) = column.values.take_if(|set| relies(set)) {
                    let plain = column.python_type.as_deref().and_then(values::base);
                    column.python_type = match &set.unchecked {
                        Some(declared) => values::render(declared),
                        None => plain.map(String::from),
                    };
                    column.values =
                        (set.unchecked).map(|own| ValueSet::new(own, Reliance::Nothing));
                }
            }
        }
    }

    pub(super) fn set_relation(&mut self, key: String, rel: Option<Rel>) {
        match rel {
            Some(mut rel) => {
                if let Rel::Table(table) = &mut rel {
                    let at = u32_range(&self.at);
                    if table.columns.iter().any(|c| c.number == 0 || c.at.end == 0) {
                        self.numbered = placed(Arc::make_mut(table), &at, self.numbered);
                    }
                }
                let rel = self.within_limits(&key, rel);
                if let Rel::Table(table) = &rel {
                    self.index(&key, table);
                }
                self.outdate(Reader::Relation(key.clone()));
                self.relations.insert(key.clone(), rel);
            }
            None => {
                self.held = self
                    .held
                    .saturating_sub(self.relations.get(&key).map_or(0, Rel::width));
                let removed = self.relations.remove(&key);
                for table in removed.iter().filter_map(Rel::table) {
                    self.leave_parents(&key, &table.parents);
                }
                self.defined.remove(&key);
                self.views.remove(&key);
                self.instead.remove(&key);
            }
        }
        self.refresh_relation(key);
    }

    pub(super) fn refresh_relation(&mut self, key: String) {
        if self.cache.is_none() {
            return;
        }
        let bare = key.split_once('.').map_or(key.as_str(), |(_, name)| name);
        let readers: Vec<String> = [key.as_str(), bare]
            .iter()
            .filter_map(|name| self.returned_by.get(*name))
            .flatten()
            .cloned()
            .collect();
        for reader in readers {
            self.refresh_function(reader);
        }
        self.stale_relations.insert(key, 0);
    }

    fn within_limits(&mut self, key: &str, rel: Rel) -> Rel {
        self.held = self
            .held
            .saturating_sub(self.relations.get(key).map_or(0, Rel::width));
        let rel = if self.too_wide(rel.width()) {
            self.skipped.push(("limit", key.to_string()));
            match rel {
                Rel::Table(_) => Rel::Table(Arc::new(RawTable {
                    unknown: true,
                    ..RawTable::default()
                })),
                Rel::View(_) => Rel::View(vec![Column::unknown("*")]),
            }
        } else {
            rel
        };
        self.held += rel.width();
        self.written += rel.width();
        rel
    }

    pub(super) fn too_wide(&self, width: usize) -> bool {
        width > MAX_COLUMNS || self.held + width > MAX_SCHEMA_COLUMNS + self.allowance
    }

    pub(super) fn taint(&mut self, what: Taint, name: &[String], path: &[String]) -> bool {
        match what {
            Taint::Relation => match self.lookup(&self.relations, name, path) {
                Some(key) => {
                    let parents = match self.relations.get(&key) {
                        Some(Rel::Table(table)) => table.parents.clone(),
                        _ => Vec::new(),
                    };
                    self.skipped.push(("table", name.join(".")));
                    self.outdate_readers(&key);
                    for name in std::iter::once(key.clone()).chain(self.descendants(&key)) {
                        if !self.losses.queries.contains_key(&name) {
                            self.lose(&name);
                        }
                        self.set_relation(
                            name,
                            Some(Rel::Table(Arc::new(RawTable {
                                unknown: true,
                                parents: parents.clone(),
                                ..RawTable::default()
                            }))),
                        );
                    }
                    true
                }
                None => false,
            },
            Taint::Type => match self.lookup(&self.types, name, path) {
                Some(key) => {
                    self.skipped.push(("type", name.join(".")));
                    self.enum_labels.remove(&key);
                    self.types.insert(key.clone(), TypeDef::Unknown);
                    self.refresh_type(&key);
                    true
                }
                None => false,
            },
            Taint::Function => {
                let key = self.lookup(&self.functions, name, path).or_else(|| {
                    name.last()
                        .map(|last| format!("{}.{last}", self.default_schema(path)))
                });
                if let Some(key) = key {
                    self.skipped.push(("function", name.join(".")));
                    self.functions.entry(key.clone()).or_default();
                    self.unknown_functions.insert(key.clone());
                    self.refresh_function(key);
                }
                true
            }
        }
    }

    pub(super) fn refresh_function(&mut self, key: String) {
        if self.cache.is_some() {
            self.stale_functions.insert(key);
        }
    }
}

fn move_entry<T>(map: &mut FxHashMap<String, T>, from: &str, to: &str) {
    match map.remove(from) {
        Some(moved) => map.insert(to.to_string(), moved),
        None => map.remove(to),
    };
}

pub(super) fn primary_key(table: &RawTable) -> Vec<String> {
    let mut key: Vec<_> = table.columns.iter().filter(|c| c.primary_key).collect();
    key.sort_by_key(|column| column.key_position);
    key.into_iter().map(|column| column.name.clone()).collect()
}

fn placed(table: &mut RawTable, at: &Range<u32>, mut numbered: u32) -> u32 {
    for column in &mut table.columns {
        if column.at.end == 0 {
            column.at = at.clone();
        }
        if column.number == 0 {
            numbered += 1;
            column.number = numbered;
        }
    }
    numbered
}

pub(super) fn u32_range(at: &Range<usize>) -> Range<u32> {
    let cut = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    cut(at.start)..cut(at.end)
}

pub(super) fn name_check(
    table: &mut RawTable,
    bare: &str,
    name: Option<&Ident>,
    expr: &Expr,
    dialect: SqlDialect,
) {
    let reads = columns_read(expr, dialect, &|root| table.has_column(root));
    let proof = proves(expr, &table.columns, dialect).then(|| Box::new(expr.clone()));
    let Some(named) = table.named_checks.as_deref_mut() else {
        return;
    };
    let name = match name {
        Some(name) => fold(name, dialect),
        None => {
            let mut read = table.columns.iter().filter(|c| reads.contains(&c.name));
            let base = match (read.next(), read.next()) {
                (Some(only), None) => format!("{bare}_{}_check", only.name),
                _ => format!("{bare}_check"),
            };
            named.free_name(base)
        }
    };
    named.unsure |= name.len() > 63;
    named.add(NamedCheck {
        name: Arc::from(name),
        proof,
        reads,
    });
}

pub(super) fn columns_read(
    expr: &Expr,
    dialect: SqlDialect,
    is_column: &dyn Fn(&str) -> bool,
) -> FxHashSet<String> {
    let mut read = ColumnsRead {
        columns: FxHashSet::default(),
        fields: FxHashSet::default(),
        dialect,
        is_column,
    };
    let _ = expr.visit(&mut read);
    read.columns
}

struct ColumnsRead<'a> {
    columns: FxHashSet<String>,
    fields: FxHashSet<*const Expr>,
    dialect: SqlDialect,
    is_column: &'a dyn Fn(&str) -> bool,
}

impl Visitor for ColumnsRead<'_> {
    type Break = ();

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        let ident = match expr {
            Expr::Identifier(ident) => Some(ident),
            Expr::CompoundIdentifier(parts) => parts.last(),
            Expr::CompoundFieldAccess { root, access_chain } => {
                let whole_row = matches!(strip(root), Expr::Identifier(row)
                    if !(self.is_column)(&fold(row, self.dialect)));

                let fields = access_chain.iter().filter_map(|access| match access {
                    AccessExpr::Dot(field) => Some(std::ptr::from_ref(field)),
                    AccessExpr::Subscript(_) => None,
                });
                self.fields.extend(fields.skip(usize::from(whole_row)));
                None
            }
            _ => None,
        };
        let column = ident.filter(|_| !self.fields.contains(&std::ptr::from_ref(expr)));
        self.columns
            .extend(column.map(|ident| fold(ident, self.dialect)));
        ControlFlow::Continue(())
    }
}

pub(super) fn forget_values(column: &mut Column, dialect: SqlDialect) {
    let (Some(python), Some(sql)) = (&column.python_type, &column.sql_type) else {
        return;
    };
    let name = sql.split(['(', '<']).next().unwrap_or_default().trim();
    let checkable = matches!(
        name,
        "TEXT" | "VARCHAR" | "SMALLINT" | "INT" | "BIGINT" | "TINYINT" | "MEDIUMINT"
    );
    if checkable && values::parse(python).is_some() {
        column.python_type = typed(sql.clone(), None, dialect).0;
        column.values = None;
    } else if let Some(own) = column.values.take_if(|set| set.unchecked.is_some()) {
        column.values = own
            .unchecked
            .map(|own| ValueSet::new(own, Reliance::Nothing));
        column.python_type = column.values.as_ref().and_then(|own| values::render(own));
    }
}
