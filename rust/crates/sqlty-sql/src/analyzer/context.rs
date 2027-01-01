use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use rustc_hash::FxHashMap;
use sqlparser::ast::{Query, Select};
use sqlparser::tokenizer::{Location, Span};

use crate::catalog::Lookup;
use crate::diagnostics::Diagnostics;

use super::dialect::SqlDialect;
use super::facts::Facts;
use super::foreign_keys::Enclosing;
use super::inference::RuleRef;
use super::merged::Merges;
use super::misplaced_calls::Clause;
use super::operand_types::UnknownReads;
use super::sent::Accepted;
use super::sources::Scope;
use super::text_names::SourceText;
use super::{Inferred, SchemaData};
use crate::column::Column;

#[derive(Clone)]
pub(super) struct Analyzer<'a> {
    pub(super) schema: Rc<Lookup<'a>>,
    pub(super) dialect: SqlDialect,
    pub(super) virtuals: Virtuals,
    pub(super) diag: Diagnostics,
    pub(super) outer: Rc<Scope>,
    pub(super) merged: Rc<Merges>,
    pub(super) facts: Facts,
    pub(super) explain: Option<Explained>,
    pub(super) source: Option<Rc<SourceText>>,
    pub(super) view_names: Rc<RefCell<HashMap<String, Rc<NameIndex>>>>,
    pub(super) tenant_sink: Option<Rc<TenantSink>>,
    pub(super) cte_orders: CteOrders,
    pub(super) param_nulls: Rc<Cell<bool>>,
    pub(super) unknown_reads: Rc<UnknownReads>,
    pub(super) numbers: Rc<Numbers>,
    pub(super) enclosing: Option<Rc<Enclosing<'a>>>,
    pub(super) barring: Option<Clause>,
    pub(super) barred: Option<Rc<Barred>>,
    pub(super) accepted: Option<Accepted>,
    pub(super) per_group: bool,
}

#[derive(Clone, Default)]
struct Empty {
    virtuals: Virtuals,
    outer: Rc<Scope>,
    merged: Rc<Merges>,
    facts: Facts,
    numbers: Rc<Numbers>,
}

thread_local! {
    static EMPTY: Empty = Empty::default();
}

impl<'a> Analyzer<'a> {
    pub(super) fn new(schema: &'a SchemaData, dialect: SqlDialect) -> Self {
        let empty = EMPTY.with(Empty::clone);
        Analyzer {
            schema: Rc::new(Lookup::new(schema)),
            dialect,
            virtuals: Virtuals {
                memo: SubqueryMemo::default(),
                ..empty.virtuals
            },
            diag: Diagnostics::default(),
            outer: empty.outer,
            merged: empty.merged,
            facts: empty.facts,
            explain: None,
            source: None,
            view_names: Rc::default(),
            cte_orders: CteOrders::default(),
            tenant_sink: None,
            param_nulls: Rc::default(),
            unknown_reads: Rc::default(),
            numbers: empty.numbers,
            enclosing: None,
            barring: None,
            barred: None,
            accepted: None,
            per_group: false,
        }
    }

    pub(super) fn virtual_columns(&self, table: &str) -> Option<&[Column]> {
        self.virtuals.get(table).or_else(|| self.schema.view(table))
    }

    pub(super) fn virtual_column(&self, table: &str, column: &str) -> Option<Option<&Column>> {
        let columns = self.virtual_columns(table)?;
        let index = self.name_index(table, columns);
        let same = |name: &str| self.same_column(name, column);
        Some(match index {
            Some(index) => index.find(columns, column, same),
            None => columns.iter().find(|col| same(&col.name)),
        })
    }

    pub(super) fn view_column<'c>(
        &self,
        view: &str,
        columns: &'c [Column],
        column: &str,
    ) -> Option<&'c Column> {
        let same = |name: &str| self.same_column(name, column);
        match self.view_index(view, columns) {
            Some(index) => index.find(columns, column, same),
            None => columns.iter().find(|col| same(&col.name)),
        }
    }

    pub(super) fn has_unknown_star(&self, table: &str) -> bool {
        let Some(columns) = self.virtual_columns(table) else {
            return false;
        };
        match self.name_index(table, columns) {
            Some(index) => index.0.get("*").is_some_and(|stars| {
                stars
                    .iter()
                    .any(|&at| columns[at as usize].is_unknown_star())
            }),
            None => columns.iter().any(Column::is_unknown_star),
        }
    }

    fn name_index(&self, table: &str, columns: &[Column]) -> Option<Rc<NameIndex>> {
        match self.virtuals.names.get(table) {
            Some(index) => Some(Rc::clone(index)),
            None if self.virtuals.contains_key(table) => None,
            None => self.view_index(table, columns),
        }
    }

    fn view_index(&self, view: &str, columns: &[Column]) -> Option<Rc<NameIndex>> {
        if columns.len() <= INDEXED_WIDTH {
            return None;
        }
        if let Some(index) = self.view_names.borrow().get(view) {
            return Some(Rc::clone(index));
        }
        let index = Rc::new(NameIndex::of(columns)?);
        self.view_names
            .borrow_mut()
            .insert(view.to_string(), Rc::clone(&index));
        Some(index)
    }

    pub(super) fn same_column(&self, name: &str, column: &str) -> bool {
        if matches!(self.dialect, SqlDialect::Postgres(_)) {
            name == column
        } else {
            name.to_lowercase() == column
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Virtuals {
    tables: Rc<HashMap<String, Rc<[Column]>>>,
    names: Rc<HashMap<String, Rc<NameIndex>>>,
    keys: Rc<HashMap<String, Vec<String>>>,
    single: Rc<HashSet<String>>,
    filled: Rc<HashSet<String>>,
    given: Rc<HashSet<String>>,
    tenancy: Rc<HashMap<String, Rc<Carried>>>,
    pub(super) memo: SubqueryMemo,
}

impl Virtuals {
    pub(super) fn get(&self, table: &str) -> Option<&[Column]> {
        self.tables.get(table).map(|columns| &**columns)
    }

    pub(super) fn rows(&self, table: &str) -> Option<Rows> {
        Some(Rows {
            columns: Rc::clone(self.tables.get(table)?),
            names: self.names.get(table).cloned(),
        })
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.tables
            .keys()
            .map(String::as_str)
            .filter(|name| !name.starts_with('('))
    }

    pub(super) fn contains_key(&self, table: &str) -> bool {
        self.tables.contains_key(table)
    }

    pub(super) fn insert(&mut self, table: String, columns: Vec<Column>) {
        self.set_key(&table, None);
        self.set_single(&table, false);
        self.set_filled(&table, false);
        self.set_given(&table, false);
        if self.tenancy.contains_key(&table) {
            Rc::make_mut(&mut self.tenancy).remove(&table);
        }
        match NameIndex::of(&columns) {
            Some(index) => {
                Rc::make_mut(&mut self.names).insert(table.clone(), Rc::new(index));
            }
            None if self.names.contains_key(&table) => {
                Rc::make_mut(&mut self.names).remove(&table);
            }
            None => {}
        }
        Rc::make_mut(&mut self.tables).insert(table, columns.into());
        self.memo = SubqueryMemo::default();
    }

    pub(super) fn key(&self, table: &str) -> Option<&[String]> {
        self.keys.get(table).map(Vec::as_slice)
    }

    pub(super) fn is_single(&self, table: &str) -> bool {
        self.single.contains(table)
    }

    pub(super) fn any_single(&self) -> bool {
        !self.single.is_empty()
    }

    pub(super) fn set_single(&mut self, table: &str, single: bool) {
        mark(&mut self.single, table, single);
    }

    pub(super) fn is_filled(&self, table: &str) -> bool {
        self.filled.contains(table)
    }

    pub(super) fn set_filled(&mut self, table: &str, filled: bool) {
        mark(&mut self.filled, table, filled);
    }

    pub(super) fn is_given(&self, table: &str) -> bool {
        self.given.contains(table)
    }

    pub(super) fn set_given(&mut self, table: &str, given: bool) {
        mark(&mut self.given, table, given);
    }

    pub(super) fn carried(&self, table: &str) -> Option<&Carried> {
        self.tenancy.get(table).map(|carried| &**carried)
    }

    pub(super) fn set_carried(&mut self, table: &str, carried: Option<Carried>) {
        if let Some(carried) = carried {
            Rc::make_mut(&mut self.tenancy).insert(table.to_string(), Rc::new(carried));
        }
    }

    pub(super) fn set_key(&mut self, table: &str, key: Option<Vec<String>>) {
        match key {
            Some(key) => {
                Rc::make_mut(&mut self.keys).insert(table.to_string(), key);
            }
            None if self.keys.contains_key(table) => {
                Rc::make_mut(&mut self.keys).remove(table);
            }
            None => {}
        }
    }
}

fn mark(marked: &mut Rc<HashSet<String>>, table: &str, holds: bool) {
    match holds {
        true => {
            Rc::make_mut(marked).insert(table.to_string());
        }
        false if marked.contains(table) => {
            Rc::make_mut(marked).remove(table);
        }
        false => {}
    }
}

#[derive(Clone, Debug)]
pub(super) struct Rows {
    columns: Rc<[Column]>,
    names: Option<Rc<NameIndex>>,
}

impl Rows {
    pub(super) fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.columns.iter().map(|column| column.name.as_str())
    }

    pub(super) fn find(&self, column: &str, same: impl Fn(&str) -> bool) -> Option<&Column> {
        match &self.names {
            Some(index) => index.find(&self.columns, column, same),
            None => self.columns.iter().find(|col| same(&col.name)),
        }
    }
}

impl PartialEq for Rows {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.columns, &other.columns) || self.columns == other.columns
    }
}

impl Eq for Rows {}

const INDEXED_WIDTH: usize = 64;

#[derive(Debug)]
pub(super) struct NameIndex(HashMap<String, Vec<u32>>);

impl NameIndex {
    pub(super) fn of(columns: &[Column]) -> Option<Self> {
        (columns.len() > INDEXED_WIDTH).then(|| {
            let mut names: HashMap<String, Vec<u32>> = HashMap::new();
            for (at, column) in (0..).zip(columns) {
                names
                    .entry(column.name.to_lowercase())
                    .or_default()
                    .push(at);
            }
            NameIndex(names)
        })
    }

    fn find<'c>(
        &self,
        columns: &'c [Column],
        column: &str,
        same: impl Fn(&str) -> bool,
    ) -> Option<&'c Column> {
        self.0
            .get(&*column.to_lowercase())?
            .iter()
            .map(|&at| &columns[at as usize])
            .find(|col| same(&col.name))
    }
}

pub(super) type SubqueryColumns = Rc<Inferred<Option<Vec<Column>>>>;

struct Entry {
    query: Query,
    outer: Rc<Scope>,
    merged: Rc<Merges>,
    facts: Facts,
    barred: Option<Rc<Barred>>,
    recorded: bool,
    explained: usize,
    columns: SubqueryColumns,
}

impl Entry {
    fn same_context(&self, query: &Query, ctx: &Analyzer<'_>) -> bool {
        self.query == *query
            && self.merged == ctx.merged
            && (Rc::ptr_eq(&self.outer, &ctx.outer) || self.outer == ctx.outer)
            && self.facts == ctx.facts
    }

    fn judged(&self, ctx: &Analyzer<'_>) -> bool {
        let levels = std::iter::successors(self.barred.as_ref(), |barred| barred.parent.as_ref());
        let wanted = ctx.barred.as_ref();
        self.recorded
            && wanted.is_none_or(|wanted| levels.into_iter().any(|barred| barred == wanted))
    }
}

#[derive(Clone, Default)]
pub(super) struct SubqueryMemo(Rc<RefCell<HashMap<u64, Vec<Entry>>>>);

impl SubqueryMemo {
    pub(super) fn get(
        &self,
        key: u64,
        query: &Query,
        ctx: &Analyzer<'_>,
    ) -> Option<(SubqueryColumns, usize)> {
        let wants_record = ctx.diag.enabled();
        let map = self.0.borrow();
        map.get(&key)?
            .iter()
            .find(|entry| (!wants_record || entry.judged(ctx)) && entry.same_context(query, ctx))
            .map(|entry| (Rc::clone(&entry.columns), entry.explained))
    }

    pub(super) fn insert(
        &self,
        key: u64,
        query: &Query,
        ctx: &Analyzer<'_>,
        found: (SubqueryColumns, usize),
    ) {
        let mut map = self.0.borrow_mut();
        let bucket = map.entry(key).or_default();
        bucket.retain(|old| old.recorded || !old.same_context(query, ctx));
        bucket.push(Entry {
            query: query.clone(),
            outer: Rc::clone(&ctx.outer),
            merged: Rc::clone(&ctx.merged),
            facts: ctx.facts.clone(),
            barred: ctx.barred.clone(),
            recorded: ctx.diag.enabled(),
            explained: found.1,
            columns: found.0,
        });
    }
}

#[derive(Clone, Debug)]
pub(super) struct Carried {
    pub(super) pinned: Vec<String>,
    pub(super) unpinned: Vec<Unpinned<(String, String)>>,
}

#[derive(Clone, Debug)]
pub(super) struct Unpinned<N> {
    pub(super) message: String,
    pub(super) span: Span,
    pub(super) alternatives: Vec<Vec<Vec<N>>>,
}

#[derive(PartialEq, Eq)]
pub(super) struct Barred {
    pub(super) parent: Option<Rc<Barred>>,
    pub(super) sources: Range<usize>,
    pub(super) clause: Clause,
}

impl Barred {
    pub(super) fn clause(innermost: Option<&Self>, source: usize) -> Option<Clause> {
        std::iter::successors(innermost, |barred| barred.parent.as_deref())
            .find(|barred| barred.sources.contains(&source))
            .map(|barred| barred.clause)
    }
}

pub(super) struct TenantSink {
    pub(super) at: HashMap<*const Select, usize>,
    pub(super) found: RefCell<Vec<Option<Branch>>>,
}

pub(super) struct Branch {
    pub(super) width: usize,
    pub(super) pinned: Vec<usize>,
    pub(super) unpinned: Vec<Unpinned<usize>>,
}

#[derive(Clone, Default)]
pub(super) struct CteOrders(pub(super) Rc<RefCell<FxHashMap<usize, Order>>>);

pub(super) struct Order {
    pub(super) names: Vec<String>,
    pub(super) order: Vec<usize>,
}

pub(super) type Explained = Rc<RefCell<HashMap<usize, Vec<(Option<RuleRef>, Option<RuleRef>)>>>>;

pub(super) type Numbers = FxHashMap<Location, usize>;

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;

    #[test]
    fn virtuals_share_until_inserted_into() {
        let mut first = Virtuals::default();
        assert!(!first.contains_key("c"));
        first.insert("c".into(), vec![Column::unknown("a")]);
        let second = first.clone();
        first.insert("d".into(), Vec::new());
        assert!(second.contains_key("c"));
        assert!(!second.contains_key("d"));
        assert_eq!(first.get("c").map(<[Column]>::len), Some(1));
        assert!(first.get("d").is_some_and(<[Column]>::is_empty));
        let wide = (0..=INDEXED_WIDTH).map(|i| Column::unknown(&format!("c{i}")));
        first.insert("c".into(), wide.collect());
        assert!(first.names.contains_key("c") && !second.names.contains_key("c"));
        first.insert("c".into(), Vec::new());
        assert!(!first.names.contains_key("c"));
    }
}
