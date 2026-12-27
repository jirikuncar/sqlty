use std::ops::ControlFlow;

use rustc_hash::FxHashSet;
use sqlparser::ast::{
    AccessExpr, Assignment, AssignmentTarget, Expr, FunctionArg, FunctionArguments, Query, Visit,
    Visitor,
};

use super::context::Analyzer;
use super::inference::function_rules;
use super::memo::Reporting;
use super::names::table_key;
use super::operand_types::Unknowns;
use super::sources::Scope;
use crate::diagnostics::Rule;

impl Analyzer<'_> {
    pub(super) fn check_references(&self, expr: &Expr, scope: &Scope) {
        self.check_references_besides(expr, scope, &[]);
    }

    pub(super) fn check_written(&self, expr: &Expr, scope: &Scope) {
        let mark = self.diag.mark();
        self.check_references(expr, scope);
        self.diag
            .retain_since(mark, |rule| rule != Rule::DeprecatedColumn);
    }

    pub(super) fn check_rejected(&self, expr: &Expr, scope: &Scope) {
        let mark = self.diag.mark();
        self.check_references(expr, scope);
        self.diag
            .retain_since(mark, |rule| rule == Rule::RejectedQuery);
    }

    pub(super) fn check_assigned(&self, assignment: &Assignment, scope: &Scope) {
        let (AssignmentTarget::Tuple(columns), Expr::Subquery(query)) =
            (&assignment.target, &assignment.value)
        else {
            return self.check_references(&assignment.value, scope);
        };
        self.check_row_subquery(query, columns.len(), scope);
        self.check_references_in(
            &assignment.value,
            scope,
            &[],
            FxHashSet::from_iter([std::ptr::from_ref(query.as_ref())]),
        );
    }

    pub(super) fn check_references_besides(&self, expr: &Expr, scope: &Scope, aliases: &[&str]) {
        self.check_references_in(expr, scope, aliases, FxHashSet::default());
    }

    fn check_references_in(
        &self,
        expr: &Expr,
        scope: &Scope,
        aliases: &[&str],
        rows: FxHashSet<*const Query>,
    ) {
        if !self.diag.enabled() {
            return;
        }
        let mut visitor = References {
            analyzer: self,
            scope,
            aliases,
            depth: 0,
            not_columns: Vec::new(),
            rows,
            unknowns: Unknowns::under(expr),
        };
        let mark = self.diag.mark();
        let _ = expr.visit(&mut visitor);
        self.diag.retain_since(mark, |rule| {
            matches!(
                rule,
                Rule::UnknownTable
                    | Rule::UnknownColumn
                    | Rule::AmbiguousColumn
                    | Rule::UnknownFunction
                    | Rule::ForeignKeyMismatch
                    | Rule::EntityMismatch
                    | Rule::DeprecatedColumn
                    | Rule::TenantScope
                    | Rule::SetColumnCount
                    | Rule::PositionOutOfRange
                    | Rule::ColumnAliasCount
                    | Rule::RejectedQuery
                    | Rule::NullableNotIn
                    | Rule::CrossJoin
                    | Rule::LeadingWildcardLike
                    | Rule::UnindexedOrJoin
            )
        });
    }
}

struct References<'a, 's> {
    analyzer: &'a Analyzer<'s>,
    scope: &'a Scope,
    aliases: &'a [&'a str],
    depth: usize,
    not_columns: Vec<*const Expr>,
    rows: FxHashSet<*const Query>,
    unknowns: Unknowns<'a>,
}

impl Visitor for References<'_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        if self.depth == 0 {
            let _ = self
                .analyzer
                .subquery_columns(query, self.scope, Reporting::Record);
        }
        self.depth += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        self.depth -= 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match expr {
            Expr::Function(function) => {
                if let FunctionArguments::List(list) = &function.args {
                    self.not_columns
                        .extend(list.args.iter().filter_map(|arg| match arg {
                            FunctionArg::ExprNamed { name, .. } => Some(std::ptr::from_ref(name)),
                            _ => None,
                        }));
                    self.not_columns
                        .extend(self.analyzer.sequence_argument(function, &list.args));
                }
            }
            Expr::CompoundFieldAccess { access_chain, .. } => {
                self.not_columns
                    .extend(access_chain.iter().filter_map(|access| match access {
                        AccessExpr::Dot(field) => Some(std::ptr::from_ref(field)),
                        AccessExpr::Subscript(_) => None,
                    }));
            }
            _ => {}
        }
        if self
            .not_columns
            .iter()
            .any(|&name| std::ptr::eq(name, expr))
        {
            return ControlFlow::Continue(());
        }
        if let (Expr::Function(function), 0) = (expr, self.depth) {
            let analyzer = self.analyzer;
            let unknown = !function_rules(&analyzer.builtin_name(&function.name))
                .iter()
                .any(|rule| {
                    (rule.extension == 0 && !rule.flavored())
                        || rule.available(analyzer.dialect, analyzer.schema.server())
                })
                && !analyzer.schema.is_empty()
                && !analyzer
                    .schema
                    .defines_function(&table_key(&function.name, analyzer.dialect));
            if unknown {
                let _ = analyzer.expr(expr, self.scope);
            }
        }
        let column = match expr {
            Expr::Identifier(ident) => {
                (ident.quote_style.is_some() || !ident.value.eq_ignore_ascii_case("default"))
                    && !self
                        .aliases
                        .iter()
                        .any(|alias| alias.eq_ignore_ascii_case(&ident.value))
            }
            Expr::CompoundIdentifier(_) => true,
            _ => false,
        };
        if self.depth == 0 && column {
            let _ = self.analyzer.expr(expr, self.scope);
        }
        if self.depth == 0 {
            self.analyzer.name_compared_members(expr, self.scope);
            self.analyzer
                .check_operator(expr, self.scope, &self.unknowns);
            self.analyzer.check_not_in(expr, self.scope);
            self.analyzer
                .check_subquery_width(expr, self.scope, &mut self.rows);
        }
        ControlFlow::Continue(())
    }
}
