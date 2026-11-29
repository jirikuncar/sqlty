//! Column references outside the result columns, those of `WHERE`, `JOIN ... ON` and
//! the values and conditions of INSERT, UPDATE and DELETE, and those typing a result
//! column does not need, as in `x IS NULL` or `x::int`. Only whether each name exists
//! is checked, of columns and of functions: the types of these columns do not reach the
//! result.

use std::ops::ControlFlow;

use sqlparser::ast::{AccessExpr, Expr, FunctionArg, FunctionArguments, Query, Visit, Visitor};

use super::inference::function_rules;
use super::memo::Reporting;
use super::names::table_key;
use super::query::Analyzer;
use super::scope::Scope;
use crate::diagnostics::Rule;

impl Analyzer<'_> {
    /// Resolves every column and function `expr` reads in `scope`, recording only
    /// `unknown-column`, `unknown-table`, `ambiguous-column` and `unknown-function`. A subquery is
    /// analyzed in its own scope, correlated with `scope`.
    pub(super) fn check_references(&self, expr: &Expr, scope: &Scope) {
        self.check_references_besides(expr, scope, &[]);
    }

    /// [`Analyzer::check_references`] of a column a statement writes, which reads nothing
    /// deprecated: a target of a multi-table `UPDATE`, or `EXCLUDED`, the row an upsert writes.
    pub(super) fn check_written(&self, expr: &Expr, scope: &Scope) {
        let mark = self.diag.mark();
        self.check_references(expr, scope);
        self.diag
            .retain_since(mark, |rule| rule != Rule::DeprecatedColumn);
    }

    /// [`Analyzer::check_references`], reading a bare name among `aliases` as the result
    /// column it names, as SQLite does in `WHERE` and MySQL in `GROUP BY` and `ORDER BY`.
    pub(super) fn check_references_besides(&self, expr: &Expr, scope: &Scope, aliases: &[&str]) {
        if !self.diag.enabled() {
            return;
        }
        let mut visitor = References {
            analyzer: self,
            scope,
            aliases,
            depth: 0,
            not_columns: Vec::new(),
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
            )
        });
    }
}

struct References<'a, 's> {
    analyzer: &'a Analyzer<'s>,
    scope: &'a Scope,
    /// Result column aliases a bare name may refer to.
    aliases: &'a [&'a str],
    /// How many subqueries deep the visit is; only the outermost names are resolved here.
    depth: usize,
    /// Names that are not columns: named arguments, as in `make_interval(days => 3)`, and
    /// fields, as in `(p).x`.
    not_columns: Vec<*const Expr>,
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
                    rule.extension == 0
                        || rule.available(analyzer.dialect, analyzer.schema.extensions())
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
                // `DEFAULT` in `VALUES` and `SET` is a keyword, not a column.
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
        }
        ControlFlow::Continue(())
    }
}
