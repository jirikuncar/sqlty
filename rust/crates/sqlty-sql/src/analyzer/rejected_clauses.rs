use std::ops::ControlFlow;

use sqlparser::ast::{
    Distinct, Expr, Function, FunctionArg, GroupByExpr, Ident, Query, Select, Spanned,
    UnaryOperator, Value, Values, Visit, Visitor,
};

use super::context::Analyzer;
use crate::catalog::lowercase;
use crate::diagnostics::Rule;

use super::dialect::SqlDialect;
use super::functions::arg_list;
use super::grouping::{grouping_keys, position};
use super::inference::Category;
use super::operand_types::{category, reads_unknown, type_name, untyped_string};
use super::sql_type::array_element;
use super::typed::Typed;

const JSON_BUILDERS: [&str; 4] = [
    "JSON_OBJECT",
    "JSON_ARRAY",
    "JSON_OBJECTAGG",
    "JSON_ARRAYAGG",
];

impl Analyzer<'_> {
    fn judges_postgres(&self) -> bool {
        matches!(self.dialect, SqlDialect::Postgres(_)) && self.diag.enabled()
    }

    fn reject(&self, at: &impl Spanned, problem: &str) {
        let _at = self.diag.at(at.span());
        let message = format!("{} {problem}", self.dialect.database());
        self.diag.record(Rule::RejectedQuery, message);
    }

    pub(super) fn check_constant_keys(&self, clause: &str, keys: &[&Expr]) {
        if !self.judges_postgres() {
            return;
        }
        for key in keys {
            if position(key, self.dialect).is_none() && is_constant(key) {
                self.reject(*key, &format!("rejects a constant in {clause}"));
            }
        }
    }

    pub(super) fn check_grouped_constants(&self, select: &Select) {
        if let GroupByExpr::Expressions(keys, _) = &select.group_by {
            self.check_constant_keys("GROUP BY", &grouping_keys(keys));
        }
        if let Some(Distinct::On(keys)) = &select.distinct {
            let keys: Vec<&Expr> = keys.iter().collect();
            self.check_constant_keys("DISTINCT ON", &keys);
        }
    }

    pub(super) fn check_row_lengths(&self, values: &Values) {
        if let Some(message) = self.uneven_rows(values) {
            let _at = self.diag.at(values.span());
            self.diag.record(Rule::RejectedQuery, message);
        }
    }

    pub(super) fn check_counted_rows(&self, values: &Values) {
        if let Some(message) = self.uneven_rows(values).filter(|_| self.judges_names()) {
            let _at = self.diag.at(values.span());
            self.diag
                .record_shadowed(Rule::RejectedQuery, message, Rule::InsertValueCount);
        }
    }

    fn uneven_rows(&self, values: &Values) -> Option<String> {
        let judged = matches!(self.dialect, SqlDialect::Postgres(_) | SqlDialect::Sqlite);
        let mut lengths = values.rows.iter().map(|row| row.content.len());
        let first = lengths.next();
        let uneven = judged && self.diag.enabled() && lengths.any(|n| Some(n) != first);
        let mut cells = values.rows.iter().flat_map(|row| &row.content);
        (uneven && !cells.any(is_star)).then(|| {
            format!(
                "{} rejects VALUES rows of different lengths",
                self.dialect.database()
            )
        })
    }

    pub(super) fn check_counted_columns(&self, clause: &str, count: &Expr) -> bool {
        let mut own = OwnColumn {
            analyzer: self,
            queries: 0,
        };
        let ControlFlow::Break(Some(column)) = count.visit(&mut own) else {
            return false;
        };
        self.reject(&column, &format!("rejects column `{column}` in {clause}"));
        true
    }

    pub(super) fn check_json_returning(&self, func: &Function, returned: &Typed) {
        let name = self.builtin_name(&func.name);
        if !self.judges_postgres() || !JSON_BUILDERS.contains(&name.as_str()) {
            return;
        }
        let other = |sql: &&str| {
            category(sql)
                .is_some_and(|c| !matches!(c, Category::String | Category::Bytes | Category::Json))
        };
        if let Some(sql) = type_name(returned).filter(other) {
            let problem = format!("cannot return JSON from `{}` as {sql}", func.name);
            self.reject(&func.name, &problem);
        }
    }

    pub(super) fn check_elements(&self, func: &Function, args: &[&Expr], typed: &[Typed]) {
        let name = self.builtin_name(&func.name);
        let compared: &[usize] = match name.as_str() {
            "ARRAY_APPEND" | "ARRAY_REMOVE" | "ARRAY_POSITION" | "ARRAY_POSITIONS"
            | "ARRAY_PREPEND" | "ARRAY_CAT" => &[0, 1],
            "ARRAY_REPLACE" => &[0, 1, 2],
            _ => return,
        };
        let element = |&at: &usize| {
            let (arg, typed) = (args.get(at)?, typed.get(at)?);
            let found = category(innermost(type_name(typed)?))?;
            (untyped_string(arg).is_none() && !reads_unknown(arg)).then_some(found)
        };
        let mut found = compared.iter().filter_map(element);
        let first = found.next();
        if found.any(|other| Some(other) != first) {
            let written: Vec<&str> = (typed.iter())
                .map(|typed| type_name(typed).unwrap_or("unknown"))
                .collect();
            let _at = self.diag.at(func.name.span());
            let message = format!(
                "no {} `{}` takes ({})",
                self.dialect.database(),
                func.name,
                written.join(", ")
            );
            self.diag.record(Rule::RejectedQuery, message);
        }
    }
}

fn names_an_argument(func: &Function) -> bool {
    let unnamed = |arg: &FunctionArg| matches!(arg, FunctionArg::Unnamed(_));
    !arg_list(&func.args).iter().all(unnamed)
}

fn is_star(cell: &Expr) -> bool {
    matches!(cell, Expr::Wildcard(_) | Expr::QualifiedWildcard(..))
}

fn innermost(mut sql: &str) -> &str {
    while let Some(element) = array_element(sql) {
        sql = element;
    }
    sql
}

fn is_constant(mut key: &Expr) -> bool {
    let mut negated = false;
    loop {
        key = match key {
            Expr::Nested(inner) => inner,
            Expr::UnaryOp {
                op: UnaryOperator::Minus,
                expr,
            } => {
                negated = true;
                expr
            }
            Expr::Value(value) => {
                return match value.value {
                    Value::Number(..) => true,
                    Value::Null
                    | Value::SingleQuotedString(_)
                    | Value::EscapedStringLiteral(_)
                    | Value::DollarQuotedString(_) => !negated,
                    _ => false,
                }
            }
            _ => return false,
        };
    }
}

struct OwnColumn<'a, 's> {
    analyzer: &'a Analyzer<'s>,
    queries: usize,
}

impl OwnColumn<'_, '_> {
    fn owns(&self, qualifier: Option<&Ident>) -> bool {
        let outer = &self.analyzer.outer;
        outer.is_empty()
            || qualifier.is_some_and(|table| outer.position(&lowercase(&table.value)).is_none())
    }
}

impl Visitor for OwnColumn<'_, '_> {
    type Break = Option<Expr>;

    fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<Option<Expr>> {
        self.queries += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<Option<Expr>> {
        self.queries -= 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<Option<Expr>> {
        let own = match expr {
            Expr::Function(func) if names_an_argument(func) => return ControlFlow::Break(None),
            _ if self.queries > 0 => false,
            Expr::Identifier(_) => self.owns(None),
            Expr::CompoundIdentifier(parts) => self.owns(parts.iter().rev().nth(1)),
            _ => false,
        };
        match own {
            true => ControlFlow::Break(Some(expr.clone())),
            false => ControlFlow::Continue(()),
        }
    }
}
