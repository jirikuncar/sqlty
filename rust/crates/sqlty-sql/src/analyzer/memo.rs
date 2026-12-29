use std::hash::{Hash, Hasher};
use std::rc::Rc;

use sqlparser::ast::Query;

use super::context::{Analyzer, SubqueryColumns};
use super::sources::Scope;
use super::Inferred;
use crate::column::Column;
use rustc_hash::FxHasher;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reporting {
    Record,
    Silent,
}

fn digest(query: &Query) -> u64 {
    let mut hasher = FxHasher::default();
    query.hash(&mut hasher);
    hasher.finish()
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
        let columns = Rc::new(inner.subquery_output(query, None));
        let explained = inner.diag.explained() - before;
        memo.insert(key, query, &inner, (Rc::clone(&columns), explained));
        columns
    }
}

pub(super) fn first_column(columns: &SubqueryColumns) -> Inferred<Option<&Column>> {
    let columns = (**columns).as_ref().unwrap_or_else(|never| match *never {});
    Ok(columns.as_ref().and_then(|columns| columns.first()))
}
