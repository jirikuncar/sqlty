use std::ops::ControlFlow;

use sqlparser::ast::{
    Distinct, Expr, Function, GroupByExpr, Ident, Query, Select, Spanned, UnaryOperator, Value,
    Values, Visit, Visitor,
};

use super::context::Analyzer;
use crate::catalog::lowercase;
use crate::diagnostics::Rule;

use super::dialect::SqlDialect;
use super::grouping::{grouping_keys, position};
use super::operand_types::{category, reads_unknown, type_name, untyped_string, Category};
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
        let judged = matches!(self.dialect, SqlDialect::Postgres(_) | SqlDialect::Sqlite);
        let mut lengths = values.rows.iter().map(|row| row.content.len());
        let first = lengths.next();
        if judged && self.diag.enabled() && lengths.any(|length| Some(length) != first) {
            let _at = self.diag.at(values.span());
            self.diag
                .record(Rule::RejectedQuery, uneven_rows(self.dialect));
        }
    }

    pub(super) fn check_counted_columns(&self, clause: &str, count: &Expr) -> bool {
        let mut own = OwnColumn {
            analyzer: self,
            queries: 0,
        };
        let ControlFlow::Break(column) = count.visit(&mut own) else {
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
        let Some(sql) = type_name(returned) else {
            return;
        };
        if category(sql).is_some_and(|c| !matches!(c, Category::String | Category::Json)) {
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
            if untyped_string(arg).is_some() || reads_unknown(arg) {
                return None;
            }
            let sql = type_name(typed)?;
            category(array_element(sql).unwrap_or(sql))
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

pub(super) fn uneven_rows(dialect: SqlDialect) -> String {
    format!(
        "{} rejects VALUES rows of different lengths",
        dialect.database()
    )
}

fn is_constant(key: &Expr) -> bool {
    match key {
        Expr::Nested(inner) => is_constant(inner),
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr,
        } => {
            matches!(expr.as_ref(), Expr::Value(value) if matches!(value.value, Value::Number(..)))
        }
        Expr::Value(value) => !matches!(value.value, Value::Boolean(_) | Value::Placeholder(_)),
        _ => false,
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
    type Break = Expr;

    fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<Expr> {
        self.queries += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<Expr> {
        self.queries -= 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<Expr> {
        let own = match expr {
            _ if self.queries > 0 => false,
            Expr::Identifier(_) => self.owns(None),
            Expr::CompoundIdentifier(parts) => self.owns(parts.iter().rev().nth(1)),
            _ => false,
        };
        match own {
            true => ControlFlow::Break(expr.clone()),
            false => ControlFlow::Continue(()),
        }
    }
}
