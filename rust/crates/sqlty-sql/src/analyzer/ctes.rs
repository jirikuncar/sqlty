use std::cell::RefCell;
use std::ops::ControlFlow;
use std::rc::Rc;

use rustc_hash::FxHashMap;
use sqlparser::ast::{
    Cte, ObjectName, Query, SetExpr, Statement, TableFactor, Visit, Visitor, With,
};
use sqlparser::tokenizer::Span;

use super::dialect::SqlDialect;
use crate::catalog::fold;

#[derive(Clone, Default)]
pub(super) struct CteOrders(Rc<RefCell<FxHashMap<usize, Order>>>);

struct Order {
    names: Vec<String>,
    order: Vec<usize>,
}

impl CteOrders {
    pub(super) fn of<'w>(&self, with: &'w With, dialect: SqlDialect) -> Vec<&'w Cte> {
        let ctes = &with.cte_tables;
        if dialect != SqlDialect::Sqlite || ctes.len() < 2 {
            return ctes.iter().collect();
        }
        let key = std::ptr::from_ref(with) as usize;
        let names: Vec<String> = ctes
            .iter()
            .map(|cte| fold(&cte.alias.name, dialect))
            .collect();
        let known = |orders: &FxHashMap<usize, Order>| {
            let order = orders.get(&key).filter(|order| order.names == names)?;
            Some(order.order.iter().map(|&at| &ctes[at]).collect())
        };
        if let Some(order) = known(&self.0.borrow()) {
            return order;
        }
        let mut walk = Siblings {
            dialect,
            frames: Vec::new(),
            orders: FxHashMap::default(),
        };
        walk.push(with);
        for cte in ctes {
            let _ = cte.query.visit(&mut walk);
        }
        walk.pop();
        let mut orders = self.0.borrow_mut();
        orders.extend(walk.orders);
        known(&orders).unwrap_or_else(|| ctes.iter().collect())
    }
}

struct Siblings {
    dialect: SqlDialect,
    frames: Vec<Level>,
    orders: FxHashMap<usize, Order>,
}

struct Level {
    key: usize,
    written: Vec<String>,
    names: FxHashMap<String, usize>,
    queries: FxHashMap<usize, usize>,
    current: Option<usize>,
    reads: Vec<Vec<usize>>,
}

impl Siblings {
    fn push(&mut self, with: &With) {
        let ctes = &with.cte_tables;
        let written: Vec<String> = ctes
            .iter()
            .map(|cte| fold(&cte.alias.name, self.dialect))
            .collect();
        let mut names = FxHashMap::default();
        for (at, name) in written.iter().enumerate() {
            names.entry(name.clone()).or_insert(at);
        }
        let queries = ctes.iter().enumerate();
        let queries = queries.map(|(at, cte)| (std::ptr::from_ref(&*cte.query) as usize, at));
        self.frames.push(Level {
            key: std::ptr::from_ref(with) as usize,
            written,
            names,
            queries: queries.collect(),
            current: None,
            reads: vec![Vec::new(); ctes.len()],
        });
    }

    fn pop(&mut self) {
        let done = self.frames.pop().map(|frame| {
            let order = topological(&frame.reads);
            (
                frame.key,
                Order {
                    names: frame.written,
                    order,
                },
            )
        });
        self.orders.extend(done);
    }

    fn walking(&mut self, query: &Query, inside: bool) {
        let key = std::ptr::from_ref(query) as usize;
        let level = self.frames.last_mut().and_then(|level| {
            let at = *level.queries.get(&key)?;
            Some((level, at))
        });
        if let Some((level, at)) = level {
            level.current = inside.then_some(at);
        }
    }
}

impl Visitor for Siblings {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        self.walking(query, true);
        if let Some(with) = &query.with {
            self.push(with);
        }
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        if query.with.is_some() {
            self.pop();
        }
        self.walking(query, false);
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, relation: &ObjectName) -> ControlFlow<()> {
        let name = match relation.0.as_slice() {
            [part] => part.as_ident().map(|ident| fold(ident, self.dialect)),
            _ => None,
        };
        let Some(name) = name else {
            return ControlFlow::Continue(());
        };
        let binding = self.frames.iter_mut().rev().find_map(|frame| {
            let read = *frame.names.get(&name)?;
            Some((frame, read))
        });
        if let Some((frame, read)) = binding {
            if let Some(at) = frame.current.filter(|&at| at != read) {
                frame.reads[at].push(read);
            }
        }
        ControlFlow::Continue(())
    }
}

fn topological(reads: &[Vec<usize>]) -> Vec<usize> {
    let mut seen = vec![false; reads.len()];
    let mut order = Vec::with_capacity(reads.len());
    for root in 0..reads.len() {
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
                None => order.push(at),
            }
        }
    }
    order
}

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
    query: *const Query,
    span: Span,
    modifies: bool,
    read: bool,
}

struct Frame {
    ctes: Vec<Entry>,
    visible: usize,
    next: usize,
    inside: bool,
}

struct Walk {
    dialect: SqlDialect,
    frames: Vec<Frame>,
    scope: FxHashMap<String, Vec<(usize, usize)>>,
    function: bool,
    unused: Vec<(String, Span)>,
}

impl Walk {
    fn read(&mut self, name: &str) {
        if let Some(&(frame, cte)) = self.scope.get(name).and_then(|found| found.last()) {
            let frame = &mut self.frames[frame];
            if !(frame.inside && frame.next == cte) {
                frame.ctes[cte].read = true;
            }
        }
    }

    fn show(&mut self, visible: usize) {
        let at = self.frames.len() - 1;
        let frame = &mut self.frames[at];
        for cte in frame.visible..visible {
            let name = frame.ctes[cte].name.clone();
            self.scope.entry(name).or_default().push((at, cte));
        }
        frame.visible = frame.visible.max(visible);
    }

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
