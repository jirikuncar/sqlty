use std::cell::{OnceCell, RefCell};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rustc_hash::FxHashMap;
use sqlparser::ast::{
    Join, JoinConstraint, JoinOperator, ObjectName, Spanned, TableAlias, TableFactor,
    TableInheritance, TableWithJoins,
};
use sqlparser::tokenizer::Span;

use crate::catalog::{fold, SchemaColumn};
use crate::column::Nulls;

use super::context::Rows;
use super::dialect::SqlDialect;
use super::facts::Shadow;
use super::names::{alias_name, object_name, table_key};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Source {
    pub(super) reference: String,
    pub(super) table: Table,
    pub(super) only: bool,
    pub(super) span: Span,
    pub(super) renames: Option<Rc<Renames>>,
    pub(super) rows: Option<Rows>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Table {
    Named(String),
    Opaque(String),
    ExtraSources,
    OneRow,
}

impl Table {
    pub(super) fn named(&self) -> Option<&str> {
        match self {
            Table::Named(key) => Some(key),
            _ => None,
        }
    }

    pub(super) fn opaque_description(&self) -> Option<&str> {
        match self {
            Table::Named(_) | Table::OneRow => None,
            Table::Opaque(description) => Some(description),
            Table::ExtraSources => Some("tables joined to the target with FROM or USING"),
        }
    }
}

impl Source {
    pub(super) fn named(reference: String, key: String) -> Self {
        Source {
            reference,
            table: Table::Named(key),
            only: false,
            span: Span::empty(),
            renames: None,
            rows: None,
        }
    }

    pub(super) fn only(self, only: bool) -> Self {
        Source { only, ..self }
    }

    pub(super) fn nulls(&self, column: &SchemaColumn) -> Nulls {
        Nulls::declared(self.reads_not_null(column))
    }

    pub(super) fn reads_not_null(&self, column: &SchemaColumn) -> bool {
        column.reads_not_null() || (self.only && column.not_null)
    }

    pub(super) fn at(self, span: Span) -> Self {
        Source { span, ..self }
    }

    pub(super) fn renamed(self, renames: Option<Rc<Renames>>) -> Self {
        Source { renames, ..self }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Scope {
    sources: Vec<Source>,
    index: OnceCell<FxHashMap<Box<str>, usize>>,
    correlated: OnceCell<(Rc<Scope>, Rc<Scope>)>,
    holders: RefCell<Holders>,
    listed: OnceCell<Option<String>>,
    meant: RefCell<FxHashMap<QualifiedName, Option<Meant>>>,
}

type QualifiedName = (Option<String>, String);

pub(super) type Meant = (String, Option<String>);

#[derive(Clone, Debug, Default)]
struct Holders {
    scanned: usize,
    measured: usize,
    width: usize,
    read: usize,
    named: FxHashMap<String, Vec<usize>>,
}

const SCANNED: usize = 8;

const SEARCHED: usize = 32;

const INDEX_PRICE: usize = 4;

impl Scope {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn push(&mut self, source: Source) {
        if let Some(index) = self.index.get_mut() {
            index
                .entry(source.reference.as_str().into())
                .or_insert(self.sources.len());
        }
        self.correlated = OnceCell::new();
        self.sources.push(source);
    }

    pub(super) fn rotate_first_last(&mut self) {
        self.sources.rotate_left(1);
        self.index = OnceCell::new();
        self.correlated = OnceCell::new();
        self.holders = RefCell::default();
    }

    pub(super) fn holders(
        &self,
        column: &str,
        width: impl Fn(&Source) -> usize,
        names: impl Fn(&Source) -> Vec<String>,
    ) -> Option<Vec<usize>> {
        let len = self.sources.len();
        let mut holders = self.holders.borrow_mut();
        holders.scanned += len;
        if len <= SEARCHED || holders.scanned <= SCANNED * len {
            return None;
        }
        let measured = std::mem::replace(&mut holders.measured, len);
        holders.width += (self.sources.iter().skip(measured))
            .map(width)
            .sum::<usize>();
        if holders.scanned < INDEX_PRICE * holders.width {
            return None;
        }
        let read = std::mem::replace(&mut holders.read, len);
        for (at, source) in self.sources.iter().enumerate().skip(read) {
            for name in names(source) {
                holders.named.entry(name).or_default().push(at);
            }
        }
        let named = holders.named.get(&column.to_lowercase());
        let mut found = named.cloned().unwrap_or_default();
        found.dedup();
        Some(found)
    }

    pub(super) fn listed(
        &self,
        outer: &Rc<Scope>,
        list: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        let combined = self.with_outer(outer);
        combined.listed.get_or_init(list).clone()
    }

    pub(super) fn meant(
        &self,
        outer: &Rc<Scope>,
        named: QualifiedName,
        suggest: impl FnOnce() -> Option<Meant>,
    ) -> Option<Meant> {
        let combined = self.with_outer(outer);
        if let Some(known) = combined.meant.borrow().get(&named) {
            return known.clone();
        }
        let meant = suggest();
        combined.meant.borrow_mut().insert(named, meant.clone());
        meant
    }

    pub(super) fn with_outer(&self, outer: &Rc<Scope>) -> Rc<Scope> {
        let cached = self.correlated.get();
        if let Some((_, combined)) = cached.filter(|(seen, _)| Rc::ptr_eq(seen, outer)) {
            return Rc::clone(combined);
        }
        let combined = Rc::new(Scope::from([&self[..], &outer[..]].concat()));
        let _ = self
            .correlated
            .set((Rc::clone(outer), Rc::clone(&combined)));
        combined
    }

    pub(super) fn hidden(&self, by: &Shadow) -> Scope {
        let hide = |source: &Source| Source {
            reference: by.name(source.reference.clone()),
            ..source.clone()
        };
        self.iter().map(hide).collect()
    }

    pub(super) fn position(&self, reference: &str) -> Option<usize> {
        if self.sources.len() <= SCANNED {
            return self
                .sources
                .iter()
                .position(|source| source.reference == reference);
        }
        let index = self.index.get_or_init(|| {
            let mut index = FxHashMap::default();
            for (at, source) in self.sources.iter().enumerate() {
                index.entry(source.reference.as_str().into()).or_insert(at);
            }
            index
        });
        index.get(reference).copied()
    }

    pub(super) fn find(&self, reference: &str) -> Option<&Source> {
        self.position(reference).map(|at| &self.sources[at])
    }

    pub(super) fn reads(&self, reference: &str) -> bool {
        self.position(reference).is_some()
    }
}

impl std::ops::Deref for Scope {
    type Target = [Source];

    fn deref(&self) -> &[Source] {
        &self.sources
    }
}

impl From<Vec<Source>> for Scope {
    fn from(sources: Vec<Source>) -> Self {
        Self {
            sources,
            index: OnceCell::new(),
            correlated: OnceCell::new(),
            holders: RefCell::default(),
            listed: OnceCell::new(),
            meant: RefCell::default(),
        }
    }
}

impl FromIterator<Source> for Scope {
    fn from_iter<I: IntoIterator<Item = Source>>(sources: I) -> Self {
        Vec::from_iter(sources).into()
    }
}

impl IntoIterator for Scope {
    type Item = Source;
    type IntoIter = std::vec::IntoIter<Source>;

    fn into_iter(self) -> Self::IntoIter {
        self.sources.into_iter()
    }
}

impl<'s> IntoIterator for &'s Scope {
    type Item = &'s Source;
    type IntoIter = std::slice::Iter<'s, Source>;

    fn into_iter(self) -> Self::IntoIter {
        self.sources.iter()
    }
}

impl Scope {
    pub(super) fn star_sources(&self, reference: Option<&str>) -> Vec<Source> {
        match reference {
            Some(reference) => {
                let reference = reference.to_lowercase();
                let source = self.find(&reference).cloned();
                vec![source.unwrap_or_else(|| Source::named(reference.clone(), reference))]
            }
            None => self
                .iter()
                .filter(|source| source.table != Table::ExtraSources)
                .cloned()
                .collect(),
        }
    }

    pub(super) fn star_tables(&self, reference: Option<&str>) -> Vec<Table> {
        self.star_sources(reference)
            .into_iter()
            .map(|source| source.table)
            .collect()
    }
}

impl PartialEq for Scope {
    fn eq(&self, other: &Self) -> bool {
        self.sources == other.sources
    }
}

pub(super) fn table_scope(factor: &TableFactor, dialect: SqlDialect) -> Scope {
    vec![table_source(factor, dialect)].into()
}

pub(super) fn table_source(factor: &TableFactor, dialect: SqlDialect) -> Source {
    match factor {
        TableFactor::Table {
            name,
            alias,
            args: None,
            inheritance,
            ..
        } => {
            let only = matches!(inheritance, Some(TableInheritance::Only { .. }));
            let key = table_key(name, dialect).into_owned();
            Source::named(written_reference(name, alias.as_ref()), key)
                .only(only)
                .at(written_at(factor))
        }
        other => opaque_source(other),
    }
}

pub(super) fn reference_of(factor: &TableFactor) -> String {
    match factor {
        TableFactor::Table {
            name,
            alias,
            args: None,
            ..
        } => written_reference(name, alias.as_ref()),
        other => opaque_source(other).reference,
    }
}

pub(super) fn written_reference(name: &ObjectName, alias: Option<&TableAlias>) -> String {
    alias.map_or_else(
        || object_name(name),
        |alias| alias.name.value.to_lowercase(),
    )
}

pub(super) fn written_at(factor: &TableFactor) -> Span {
    let alias = match factor {
        TableFactor::Table { name, alias, .. } => {
            let name = name.0.iter().map(Spanned::span);
            return Span::union_iter(name.chain(alias.iter().map(|alias| alias.name.span)));
        }
        TableFactor::Derived { alias, .. }
        | TableFactor::TableFunction { alias, .. }
        | TableFactor::Function { alias, .. }
        | TableFactor::UNNEST { alias, .. }
        | TableFactor::JsonTable { alias, .. }
        | TableFactor::NestedJoin { alias, .. } => alias,
        _ => &None,
    };
    alias
        .as_ref()
        .map_or(Span::empty(), |alias| alias.name.span)
}

pub(super) fn derived_table(factor: &TableFactor) -> String {
    match factor {
        TableFactor::Derived {
            alias: Some(alias), ..
        } => format!("({})", alias.name.value.to_lowercase()),
        _ => format!("(#{factor:p})"),
    }
}

pub(super) fn opaque_source(factor: &TableFactor) -> Source {
    let (alias, description) = match factor {
        TableFactor::Table {
            name,
            alias,
            args: Some(_),
            ..
        } => (alias, format!("table function {}", object_name(name))),
        TableFactor::Table { name, alias, .. } => {
            (alias, format!("system catalog {}", object_name(name)))
        }
        TableFactor::Derived { alias, .. } => (alias, "subquery without an alias".to_string()),
        TableFactor::UNNEST { alias, .. } => (alias, "UNNEST".to_string()),
        TableFactor::TableFunction { alias, .. } | TableFactor::Function { alias, .. } => {
            (alias, "table function".to_string())
        }
        other => (&None, format!("table expression `{other}`")),
    };
    let reference = alias
        .as_ref()
        .map(|alias| alias.name.value.to_lowercase())
        .unwrap_or_default();
    Source {
        reference,
        table: Table::Opaque(description),
        only: false,
        span: written_at(factor),
        renames: None,
        rows: None,
    }
}

pub(super) fn relations(from: &[TableWithJoins]) -> std::vec::IntoIter<&TableFactor> {
    fn push<'a>(table: &'a TableWithJoins, into: &mut Vec<&'a TableFactor>) {
        for factor in
            std::iter::once(&table.relation).chain(table.joins.iter().map(|j| &j.relation))
        {
            match factor {
                TableFactor::NestedJoin {
                    table_with_joins,
                    alias: None,
                } => push(table_with_joins, into),
                other => into.push(other),
            }
        }
    }
    let mut factors = Vec::new();
    for table in from {
        push(table, &mut factors);
    }
    factors.into_iter()
}

pub(super) fn any_merging_join(from: &[TableWithJoins]) -> bool {
    any_join(from, merges_columns)
}

pub(super) fn any_outer_join(from: &[TableWithJoins]) -> bool {
    any_join(from, |join| extends_left(join) || extends_right(join))
}

pub(super) fn extends_left(join: &Join) -> bool {
    matches!(
        join.join_operator,
        JoinOperator::Right(_) | JoinOperator::RightOuter(_) | JoinOperator::FullOuter(_)
    )
}

pub(super) fn extends_right(join: &Join) -> bool {
    matches!(
        join.join_operator,
        JoinOperator::Left(_)
            | JoinOperator::LeftOuter(_)
            | JoinOperator::FullOuter(_)
            | JoinOperator::OuterApply
    )
}

fn any_join(from: &[TableWithJoins], wanted: fn(&Join) -> bool) -> bool {
    let nested = |factor: &TableFactor| match factor {
        TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } => any_join(std::slice::from_ref(table_with_joins), wanted),
        _ => false,
    };
    from.iter().any(|table| {
        nested(&table.relation)
            || table
                .joins
                .iter()
                .any(|join| wanted(join) || nested(&join.relation))
    })
}

pub(super) fn relation_name(factor: &TableFactor) -> Option<String> {
    let alias = match factor {
        TableFactor::Table { name, alias, .. } | TableFactor::Function { name, alias, .. } => {
            return Some(written_reference(name, alias.as_ref()))
        }
        TableFactor::UNNEST { alias, .. } => {
            return Some(alias.as_ref().map_or_else(
                || "unnest".to_string(),
                |alias| alias.name.value.to_lowercase(),
            ))
        }
        TableFactor::XmlTable { alias, .. } => {
            return Some(alias.as_ref().map_or_else(
                || "xmltable".to_string(),
                |alias| alias.name.value.to_lowercase(),
            ))
        }
        TableFactor::Derived { alias, .. } | TableFactor::JsonTable { alias, .. } => alias.as_ref(),
        _ => None,
    };
    alias.map(|alias| alias.name.value.to_lowercase())
}

pub(super) fn merged_columns(from: &[TableWithJoins], dialect: SqlDialect) -> Vec<String> {
    let mut merged = Vec::new();
    for table in from {
        for join in &table.joins {
            match join_constraint(join) {
                Some(JoinConstraint::Natural) => merged.push("*".to_string()),
                Some(JoinConstraint::Using(names)) => merged.extend(
                    names
                        .iter()
                        .filter_map(|name| name.0.last()?.as_ident())
                        .map(|ident| fold(ident, dialect)),
                ),
                _ => {}
            }
        }
        let joined = table.joins.iter().map(|join| &join.relation);
        for factor in std::iter::once(&table.relation).chain(joined) {
            if let TableFactor::NestedJoin {
                table_with_joins,
                alias: None,
            } = factor
            {
                let nested = std::slice::from_ref(&**table_with_joins);
                merged.extend(merged_columns(nested, dialect));
            }
        }
    }
    merged
}

pub(super) fn merges_columns(join: &Join) -> bool {
    use JoinOperator::*;
    matches!(
        join_constraint(join),
        Some(JoinConstraint::Using(_) | JoinConstraint::Natural)
    ) || matches!(
        join.join_operator,
        Semi(_) | LeftSemi(_) | RightSemi(_) | Anti(_) | LeftAnti(_) | RightAnti(_)
    )
}

pub(super) fn join_constraint(join: &Join) -> Option<&JoinConstraint> {
    use JoinOperator::*;
    match &join.join_operator {
        Join(c)
        | Inner(c)
        | Left(c)
        | LeftOuter(c)
        | Right(c)
        | RightOuter(c)
        | FullOuter(c)
        | CrossJoin(c)
        | Semi(c)
        | LeftSemi(c)
        | RightSemi(c)
        | Anti(c)
        | LeftAnti(c)
        | RightAnti(c)
        | StraightJoin(c)
        | AsOf { constraint: c, .. } => Some(c),
        _ => None,
    }
}

pub(super) fn resolve(reference: &str, scope: &Scope) -> Table {
    let reference = reference.to_lowercase();
    scope
        .find(&reference)
        .map_or(Table::Named(reference), |source| source.table.clone())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Renames {
    columns: Vec<Rename>,
    by_alias: HashMap<String, usize>,
    by_original: HashMap<String, usize>,
    ambiguous: HashSet<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Rename {
    pub(super) alias: String,
    pub(super) original: String,
    pub(super) spelling: String,
}

pub(super) enum Named<'r> {
    Own,
    From(&'r str),
    Replaced,
}

impl Renames {
    pub(super) fn new(
        alias: &TableAlias,
        originals: impl Iterator<Item = String>,
        dialect: SqlDialect,
    ) -> Option<Rc<Self>> {
        if alias.columns.is_empty() {
            return None;
        }
        let key = |name: &str| match dialect {
            SqlDialect::Postgres(_) => name.to_string(),
            _ => name.to_lowercase(),
        };
        let mut renames = Renames {
            columns: Vec::with_capacity(alias.columns.len()),
            by_alias: HashMap::with_capacity(alias.columns.len()),
            by_original: HashMap::with_capacity(alias.columns.len()),
            ambiguous: HashSet::new(),
        };
        let mut originals = originals;
        for (index, (column, original)) in alias.columns.iter().zip(originals.by_ref()).enumerate()
        {
            let alias = alias_name(&column.name, dialect);
            let name = key(&alias);
            match renames.by_alias.entry(name) {
                Entry::Occupied(repeated) => {
                    renames.ambiguous.insert(repeated.key().clone());
                }
                Entry::Vacant(new) => {
                    new.insert(index);
                }
            }
            renames.by_original.entry(key(&original)).or_insert(index);
            let spelling = column.name.to_string();
            renames.columns.push(Rename {
                alias,
                original,
                spelling,
            });
        }
        for kept in originals.map(|name| key(&name)) {
            if renames.by_alias.contains_key(&kept) {
                renames.ambiguous.insert(kept);
            }
        }
        Some(Rc::new(renames))
    }

    pub(super) fn named(&self, column: &str) -> Named<'_> {
        match self.by_alias.get(column) {
            Some(&index) => Named::From(&self.columns[index].original),
            None if self.by_original.contains_key(column) => Named::Replaced,
            None => Named::Own,
        }
    }

    pub(super) fn is_ambiguous(&self, column: &str) -> bool {
        self.ambiguous.contains(column)
    }

    pub(super) fn repeats_a_name(&self) -> bool {
        !self.ambiguous.is_empty()
    }

    pub(super) fn of(&self, original: &str) -> Option<&Rename> {
        self.by_original
            .get(original)
            .map(|&index| &self.columns[index])
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Rename> {
        self.columns.iter()
    }
}
