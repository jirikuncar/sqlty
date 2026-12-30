use std::ops::ControlFlow;
use std::rc::Rc;

use sqlparser::ast::{
    Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments, Ident, ObjectName, Query,
    Select, SelectItem, SelectItemQualifiedWildcardKind, SetExpr, TableFactor, Visit, Visitor,
};

use super::context::Analyzer;
use super::sources::{relations, table_source, Scope};
use crate::diagnostics::Diagnostics;

const FEW_SIBLINGS: usize = 8;

pub(super) struct Read {
    found: Vec<usize>,
    possible: Vec<usize>,
    missed: bool,
}

impl Read {
    pub(super) fn before(mut self, at: usize) -> Vec<usize> {
        self.found.retain(|&node| node < at);
        distinct(self.found)
    }

    fn all(mut self) -> Vec<usize> {
        self.found.append(&mut self.possible);
        distinct(self.found)
    }
}

fn distinct(mut nodes: Vec<usize>) -> Vec<usize> {
    nodes.sort_unstable();
    nodes.dedup();
    nodes
}

impl<'a> Analyzer<'a> {
    pub(super) fn read_by(&self, query: &Query, scope: &Scope) -> Read {
        let mut reads = Reads {
            analyzer: self,
            scope,
            inner: Vec::new(),
            ctes: false,
            read: Read {
                found: Vec::new(),
                possible: Vec::new(),
                missed: false,
            },
        };
        let _ = query.visit(&mut reads);
        reads.read
    }

    pub(super) fn outer_of(&self, query: &Query, scope: &Scope) -> Rc<Scope> {
        let read = (scope.len() > FEW_SIBLINGS).then(|| {
            let mut quiet = self.clone();
            quiet.diag = Diagnostics::default();
            quiet.read_by(query, scope)
        });
        match read.filter(|read| !read.missed) {
            Some(read) => {
                let siblings = read.all().into_iter().filter_map(|at| scope.get(at));
                Rc::new(siblings.chain(self.outer.iter()).cloned().collect())
            }
            None => scope.with_outer(&self.outer),
        }
    }
}

struct Level {
    scope: Scope,
    readable: bool,
    hidden: bool,
}

struct Reads<'r, 'a> {
    analyzer: &'r Analyzer<'a>,
    scope: &'r Scope,
    inner: Vec<Level>,
    ctes: bool,
    read: Read,
}

impl Reads<'_, '_> {
    fn is_own(&self, table: Option<&Ident>, name: &Ident) -> bool {
        (self.inner.last()).is_some_and(|level| {
            level.readable && self.analyzer.resolves_in(table, name, &level.scope)
        })
    }

    fn is_inner(&self, table: Option<&Ident>, name: &Ident) -> bool {
        (self.inner.iter()).any(|level| self.analyzer.resolves_in(table, name, &level.scope))
    }

    fn add(&mut self, node: usize, inner: bool) {
        match inner {
            true => self.read.possible.push(node),
            false => self.read.found.push(node),
        }
    }

    fn read_table(&mut self, table: &Ident) {
        if self.is_own(Some(table), table) {
            return;
        }
        let name = table.value.to_lowercase();
        let inner = self.is_inner(Some(table), table);
        match self.scope.position(&name) {
            Some(node) => self.add(node, inner),
            None => self.read.missed |= !inner && !self.analyzer.outer.reads(&name),
        }
    }

    fn read_name(&mut self, expr: &Expr, name: &Ident) {
        if self.is_own(None, name) {
            return;
        }
        let inner = self.is_inner(None, name);
        let located = self.analyzer.locate_column(expr, self.scope);
        match located.map(|(reference, ..)| self.scope.position(&reference)) {
            Some(Some(node)) => {
                self.add(node, inner || self.inner.iter().any(|level| level.hidden));
            }
            None if !inner => self.read_table(name),
            _ => {}
        }
    }

    fn level(&self, query: &Query) -> Level {
        let mut bodies = vec![query.body.as_ref()];
        let mut level = Level {
            scope: Scope::new(),
            readable: !self.ctes && !matches!(*query.body, SetExpr::SetOperation { .. }),
            hidden: false,
        };
        while let Some(body) = bodies.pop() {
            match body {
                SetExpr::Select(select) => {
                    relations(&select.from).for_each(|factor| self.add_factor(factor, &mut level));
                }
                SetExpr::SetOperation { left, right, .. } => bodies.extend([&**left, &**right]),
                _ => {}
            }
        }
        level
    }

    fn add_factor(&self, factor: &TableFactor, level: &mut Level) {
        let source = table_source(factor, self.analyzer.dialect);
        let renamed = matches!(factor, TableFactor::Table { alias: Some(alias), .. }
            if !alias.columns.is_empty());
        let table = matches!(factor, TableFactor::Table { args: None, .. });
        let readable = !renamed && self.analyzer.reads_columns(&source);
        level.readable &= readable;
        level.hidden |= !readable && (table || matches!(factor, TableFactor::Derived { .. }));
        level.scope.push(source);
    }
}

pub(super) fn whole_rows(func: &Function) -> impl Iterator<Item = &ObjectName> {
    let args = match &func.args {
        FunctionArguments::List(list) => list.args.as_slice(),
        _ => &[],
    };
    args.iter().filter_map(|arg| match arg {
        FunctionArg::Unnamed(FunctionArgExpr::QualifiedWildcard(table)) => Some(table),
        _ => None,
    })
}

fn last_ident(table: &ObjectName) -> Option<&Ident> {
    table.0.last()?.as_ident()
}

pub(super) fn qualifiers(expr: &Expr) -> Vec<&Ident> {
    match expr {
        Expr::Function(func) => whole_rows(func).filter_map(last_ident).collect(),
        Expr::CompoundIdentifier(parts) => parts.iter().rev().nth(1).into_iter().collect(),
        _ => Vec::new(),
    }
}

pub(super) fn star_qualifiers(select: &Select) -> impl Iterator<Item = &Ident> {
    select.projection.iter().filter_map(|item| match item {
        SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::ObjectName(table), _) => {
            last_ident(table)
        }
        _ => None,
    })
}

impl Visitor for Reads<'_, '_> {
    type Break = ();

    fn pre_visit_select(&mut self, select: &Select) -> ControlFlow<Self::Break> {
        star_qualifiers(select).for_each(|table| self.read_table(table));
        ControlFlow::Continue(())
    }

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<Self::Break> {
        self.ctes |= query.with.is_some();
        let level = self.level(query);
        self.inner.push(level);
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _: &Query) -> ControlFlow<Self::Break> {
        self.inner.pop();
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<Self::Break> {
        if let Expr::Identifier(name) = expr {
            self.read_name(expr, name);
        }
        for table in qualifiers(expr) {
            self.read_table(table);
        }
        ControlFlow::Continue(())
    }
}
