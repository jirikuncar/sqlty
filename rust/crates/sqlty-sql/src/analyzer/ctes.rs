//! The CTEs of a `WITH`: the order they are typed in, and `unused-cte`, a CTE that neither
//! another CTE nor the statement reads.

use std::ops::ControlFlow;

use rustc_hash::FxHashMap;
use sqlparser::ast::{
    Cte, ObjectName, Query, SetExpr, Statement, TableFactor, Visit, Visitor, With,
};
use sqlparser::tokenizer::Span;

use super::dialect::SqlDialect;
use crate::catalog::fold;

/// The CTEs of `with` in the order they are typed: as written, but in SQLite, which lets a
/// CTE read any other of its `WITH`, each after the CTEs it reads. CTEs that read each other,
/// which SQLite rejects, are typed in the order the search meets them.
pub(super) fn typing_order(with: &With, dialect: SqlDialect) -> Vec<&Cte> {
    let ctes = &with.cte_tables;
    if dialect != SqlDialect::Sqlite || ctes.len() < 2 {
        return ctes.iter().collect();
    }
    let index: FxHashMap<String, usize> = ctes
        .iter()
        .enumerate()
        .map(|(at, cte)| (fold(&cte.alias.name, dialect), at))
        .collect();
    let reads: Vec<Vec<usize>> = ctes
        .iter()
        .enumerate()
        .map(|(at, cte)| {
            let mut sibling = Siblings {
                index: &index,
                frames: Vec::new(),
                shadowed: FxHashMap::default(),
                dialect,
                read: Vec::new(),
            };
            let _ = cte.query.visit(&mut sibling);
            sibling.read.retain(|&read| read != at);
            sibling.read
        })
        .collect();
    // Depth first without recursion, so a long chain of CTEs cannot overflow the stack.
    let mut seen = vec![false; ctes.len()];
    let mut order = Vec::with_capacity(ctes.len());
    for root in 0..ctes.len() {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        let mut stack = vec![(root, 0)];
        while let Some((at, next)) = stack.pop() {
            match reads[at].get(next) {
                Some(&read) => {
                    stack.push((at, next + 1));
                    if !seen[read] {
                        seen[read] = true;
                        stack.push((read, 0));
                    }
                }
                None => order.push(&ctes[at]),
            }
        }
    }
    order
}

/// The CTEs of one `WITH` that a CTE body reads: by unqualified name, unless a `WITH`
/// inside the body binds that name.
struct Siblings<'i> {
    index: &'i FxHashMap<String, usize>,
    /// The names nested `WITH`s bind, innermost last, and how many bind each.
    frames: Vec<Vec<String>>,
    shadowed: FxHashMap<String, usize>,
    dialect: SqlDialect,
    read: Vec<usize>,
}

impl Visitor for Siblings<'_> {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        let names = query.with.iter().flat_map(|with| &with.cte_tables);
        let frame: Vec<String> = names
            .map(|cte| fold(&cte.alias.name, self.dialect))
            .collect();
        for name in &frame {
            *self.shadowed.entry(name.clone()).or_default() += 1;
        }
        self.frames.push(frame);
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        for name in self.frames.pop().into_iter().flatten() {
            self.shadowed.entry(name).and_modify(|count| *count -= 1);
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, relation: &ObjectName) -> ControlFlow<()> {
        let name = match relation.0.as_slice() {
            [part] => part.as_ident().map(|ident| fold(ident, self.dialect)),
            _ => None,
        };
        let unshadowed = name.filter(|name| self.shadowed.get(name).is_none_or(|&n| n == 0));
        self.read
            .extend(unshadowed.and_then(|name| self.index.get(&name)));
        ControlFlow::Continue(())
    }
}

/// The name and span of each CTE of `stmt` that nothing reads, innermost first. A
/// data-modifying CTE runs unread; a recursive one reading only itself never runs.
pub(super) fn unused_ctes(stmt: &Statement, dialect: SqlDialect) -> Vec<(String, Span)> {
    let mut walk = Walk {
        dialect,
        frames: Vec::new(),
        scope: FxHashMap::default(),
        function: false,
        unused: Vec::new(),
    };
    let _ = stmt.visit(&mut walk);
    walk.unused
}

struct Entry {
    name: String,
    /// The body, to know when the walk enters it.
    query: *const Query,
    span: Span,
    modifies: bool,
    read: bool,
}

struct Frame {
    ctes: Vec<Entry>,
    /// How many of `ctes` the query being walked sees.
    visible: usize,
    /// The CTE whose body the walk enters next, or is in.
    next: usize,
    /// Whether the walk is in the body of `next`.
    inside: bool,
}

struct Walk {
    dialect: SqlDialect,
    frames: Vec<Frame>,
    /// The visible CTEs of each name, innermost last, as (frame, CTE) indices.
    scope: FxHashMap<String, Vec<(usize, usize)>>,
    /// The relation visited next names a table function, not a CTE.
    function: bool,
    unused: Vec<(String, Span)>,
}

impl Walk {
    fn read(&mut self, name: &str) {
        if let Some(&(frame, cte)) = self.scope.get(name).and_then(|found| found.last()) {
            let frame = &mut self.frames[frame];
            // A recursive CTE reading itself runs only when something else reads it.
            if !(frame.inside && frame.next == cte) {
                frame.ctes[cte].read = true;
            }
        }
    }

    /// Makes the first `visible` CTEs of the innermost `WITH` visible.
    fn show(&mut self, visible: usize) {
        let at = self.frames.len() - 1;
        let frame = &mut self.frames[at];
        for cte in frame.visible..visible {
            let name = frame.ctes[cte].name.clone();
            self.scope.entry(name).or_default().push((at, cte));
        }
        frame.visible = frame.visible.max(visible);
    }

    /// Makes the CTEs of the enclosing `WITH` visible to `query` if it is the CTE body
    /// walked next, `after` it is walked or before.
    fn enter(&mut self, query: &Query, after: bool) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let next = frame.next;
        if frame
            .ctes
            .get(next)
            .is_some_and(|cte| std::ptr::eq(cte.query, query))
        {
            frame.inside = !after;
            frame.next += usize::from(after);
            self.show(next + usize::from(after));
        }
    }

    /// `TABLE name`, which sqlparser does not visit as a relation.
    fn tables(&mut self, body: &SetExpr) {
        match body {
            SetExpr::Table(table) => {
                if let (None, Some(name)) = (&table.schema_name, &table.table_name) {
                    let name = fold(name, self.dialect);
                    self.read(&name);
                }
            }
            SetExpr::SetOperation { left, right, .. } => {
                self.tables(left);
                self.tables(right);
            }
            _ => {}
        }
    }
}

impl Visitor for Walk {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        self.enter(query, false);
        if let Some(with) = &query.with {
            let ctes = with.cte_tables.iter().map(|cte| Entry {
                name: fold(&cte.alias.name, self.dialect),
                query: &*cte.query,
                span: cte.alias.name.span,
                modifies: matches!(
                    *cte.query.body,
                    SetExpr::Insert(_)
                        | SetExpr::Update(_)
                        | SetExpr::Delete(_)
                        | SetExpr::Merge(_)
                ),
                read: false,
            });
            let ctes: Vec<Entry> = ctes.collect();
            let all = ctes.len();
            self.frames.push(Frame {
                ctes,
                visible: 0,
                next: 0,
                inside: false,
            });
            // SQLite lets any CTE of a `WITH` read any other, `RECURSIVE` or not.
            if with.recursive || self.dialect == SqlDialect::Sqlite {
                self.show(all);
            }
        }
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        self.tables(&query.body);
        if let Some(frame) = self.frames.pop_if(|_| query.with.is_some()) {
            for cte in &frame.ctes[..frame.visible] {
                self.scope.get_mut(&cte.name).and_then(Vec::pop);
            }
            let unused = frame
                .ctes
                .into_iter()
                .filter(|cte| !cte.read && !cte.modifies);
            self.unused.extend(unused.map(|cte| (cte.name, cte.span)));
        }
        self.enter(query, true);
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<()> {
        self.function = matches!(factor, TableFactor::Table { args: Some(_), .. });
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, relation: &ObjectName) -> ControlFlow<()> {
        if std::mem::take(&mut self.function) {
            return ControlFlow::Continue(());
        }
        let ident = match relation.0.as_slice() {
            [part] => part.as_ident(),
            _ => None,
        };
        if let Some(ident) = ident {
            let name = fold(ident, self.dialect);
            self.read(&name);
        }
        ControlFlow::Continue(())
    }
}
