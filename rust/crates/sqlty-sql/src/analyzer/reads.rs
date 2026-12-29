use std::ops::ControlFlow;
use std::rc::Rc;

use sqlparser::ast::{
    Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments, Ident, ObjectName, Query,
    Select, SelectItem, SelectItemQualifiedWildcardKind, SetExpr, Visit, Visitor,
};

use super::context::Analyzer;
use super::sources::{relations, table_source, Scope, SCANNED};
use crate::diagnostics::Diagnostics;

pub(super) struct Read {
    found: Vec<usize>,
    missed: bool,
}

impl Read {
    pub(super) fn before(mut self, at: usize) -> Vec<usize> {
        self.found.retain(|&node| node < at);
        self.found
    }
}

impl<'a> Analyzer<'a> {
    pub(super) fn read_by(&self, query: &Query, scope: &Scope) -> Read {
        let mut reads = Reads {
            analyzer: self,
            scope,
            inner: Vec::new(),
            read: Read {
                found: Vec::new(),
                missed: false,
            },
        };
        let _ = query.visit(&mut reads);
        let mut read = reads.read;
        read.found.sort_unstable();
        read.found.dedup();
        read
    }

    pub(super) fn outer_of(&self, query: &Query, scope: &Scope) -> Rc<Scope> {
        let read = (scope.len() > SCANNED).then(|| {
            let mut quiet = self.clone();
            quiet.diag = Diagnostics::default();
            quiet.read_by(query, scope)
        });
        match read.filter(|read| !read.missed) {
            Some(read) => {
                let siblings = read.found.iter().filter_map(|&at| scope.get(at));
                Rc::new(siblings.chain(self.outer.iter()).cloned().collect())
            }
            None => scope.with_outer(&self.outer),
        }
    }
}

struct Reads<'r, 'a> {
    analyzer: &'r Analyzer<'a>,
    scope: &'r Scope,
    inner: Vec<Scope>,
    read: Read,
}

impl Reads<'_, '_> {
    fn is_inner(&self, table: Option<&Ident>, name: &Ident) -> bool {
        (self.inner.iter()).any(|scope| self.analyzer.resolves_in(table, name, scope))
    }

    fn read_table(&mut self, table: &Ident) {
        let name = table.value.to_lowercase();
        match self.scope.position(&name) {
            _ if self.is_inner(Some(table), table) => {}
            Some(node) => self.read.found.push(node),
            None => self.read.missed |= !self.analyzer.outer.reads(&name),
        }
    }

    fn read_name(&mut self, expr: &Expr, name: &Ident) {
        if self.is_inner(None, name) {
            return;
        }
        match self.analyzer.locate_column(expr, self.scope) {
            Some((reference, ..)) => self.read.found.extend(self.scope.position(&reference)),
            None => self.read_table(name),
        }
    }

    fn read_rows(&mut self, table: &ObjectName) {
        let name = table.0.last().and_then(|part| part.as_ident());
        name.into_iter().for_each(|name| self.read_table(name));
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

impl Visitor for Reads<'_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<Self::Break> {
        self.read.missed |= query.with.is_some();
        let mut bodies = vec![query.body.as_ref()];
        let mut scope = Scope::new();
        while let Some(body) = bodies.pop() {
            match body {
                SetExpr::Select(select) => relations(&select.from)
                    .for_each(|factor| scope.push(table_source(factor, self.analyzer.dialect))),
                SetExpr::SetOperation { left, right, .. } => bodies.extend([&**left, &**right]),
                _ => {}
            }
        }
        self.inner.push(scope);
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _: &Query) -> ControlFlow<Self::Break> {
        self.inner.pop();
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<Self::Break> {
        match expr {
            Expr::Function(func) => whole_rows(func).for_each(|table| self.read_rows(table)),
            Expr::Identifier(name) => self.read_name(expr, name),
            Expr::CompoundIdentifier(parts) => {
                (parts.iter().rev().nth(1).into_iter()).for_each(|table| self.read_table(table));
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, select: &Select) -> ControlFlow<Self::Break> {
        for item in &select.projection {
            if let SelectItem::QualifiedWildcard(
                SelectItemQualifiedWildcardKind::ObjectName(table),
                _,
            ) = item
            {
                self.read_rows(table);
            }
        }
        ControlFlow::Continue(())
    }
}
