use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use sqlparser::ast::Query;

use super::facts::Facts;
use super::query::Analyzer;
use super::scope::Scope;
use super::Inferred;
use crate::column::Column;
use rustc_hash::FxHasher;

pub(super) type SubqueryColumns = Rc<Inferred<Option<Vec<Column>>>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reporting {
    Record,
    Silent,
}

struct Entry {
    query: Query,
    outer: Rc<Scope>,
    merged: Rc<[String]>,
    facts: Facts,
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
}

#[derive(Clone, Default)]
pub(super) struct SubqueryMemo(Rc<RefCell<HashMap<u64, Vec<Entry>>>>);

fn digest(query: &Query) -> u64 {
    let mut hasher = FxHasher::default();
    query.hash(&mut hasher);
    hasher.finish()
}

impl SubqueryMemo {
    pub(super) fn is(&self, other: &SubqueryMemo) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn get(&self, key: u64, query: &Query, ctx: &Analyzer<'_>) -> Option<(SubqueryColumns, usize)> {
        let wants_record = ctx.diag.enabled();
        let map = self.0.borrow();
        map.get(&key)?
            .iter()
            .find(|entry| (entry.recorded || !wants_record) && entry.same_context(query, ctx))
            .map(|entry| (Rc::clone(&entry.columns), entry.explained))
    }

    fn insert(&self, key: u64, query: &Query, ctx: &Analyzer<'_>, found: (SubqueryColumns, usize)) {
        let mut map = self.0.borrow_mut();
        let bucket = map.entry(key).or_default();
        bucket.retain(|old| old.recorded || !old.same_context(query, ctx));
        bucket.push(Entry {
            query: query.clone(),
            outer: Rc::clone(&ctx.outer),
            merged: Rc::clone(&ctx.merged),
            facts: ctx.facts.clone(),
            recorded: ctx.diag.enabled(),
            explained: found.1,
            columns: found.0,
        });
    }
}

impl<'a> Analyzer<'a> {
    pub(super) fn subquery_columns(
        &self,
        query: &Query,
        scope: &Scope,
        reporting: Reporting,
    ) -> SubqueryColumns {
        let mut inner = self.correlated(scope);
        if reporting == Reporting::Silent {
            inner.diag = Default::default();
        }
        let memo = &self.virtuals.memo;
        let key = digest(query);
        if let Some((columns, explained)) = memo.get(key, query, &inner) {
            inner.diag.add_explained(explained);
            return columns;
        }
        let before = inner.diag.explained();
        let columns = Rc::new(inner.query_columns(query));
        let explained = inner.diag.explained() - before;
        memo.insert(key, query, &inner, (Rc::clone(&columns), explained));
        columns
    }
}

pub(super) fn first_column(columns: &SubqueryColumns) -> Inferred<Option<&Column>> {
    let columns = (**columns).as_ref().unwrap_or_else(|never| match *never {});
    Ok(columns.as_ref().and_then(|columns| columns.first()))
}
