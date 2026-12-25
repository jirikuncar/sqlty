use std::ops::ControlFlow;

use sqlparser::ast::{visit_expressions, Expr, Spanned, Statement};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::operand_types::{string_text, untyped_string};

impl Analyzer<'_> {
    pub(super) fn check_cast_literals(&self, stmt: &Statement, text: &str) {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) || !text.contains(['\'', '$']) {
            return;
        }
        let _ = visit_expressions(stmt, |expr| {
            let cast = match expr {
                Expr::Cast {
                    expr, data_type, ..
                } => untyped_string(expr).map(|text| (text, data_type)),
                Expr::TypedString(typed) => {
                    string_text(&typed.value.value).map(|text| (text, &typed.data_type))
                }
                _ => None,
            };
            if let Some((literal, data_type)) = cast {
                let _at = self.diag.at(expr.span());
                let (sql_type, ..) = self.schema.resolve_type(data_type, self.dialect);
                self.check_input(&sql_type, literal);
            }
            ControlFlow::<()>::Continue(())
        });
    }
}
