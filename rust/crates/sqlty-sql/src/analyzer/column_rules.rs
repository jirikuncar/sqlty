use sqlparser::ast::{BinaryOperator, CastKind, Expr};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::functions::positional_args;
use super::inference::RuleRef;
use super::sources::Scope;
use super::type_algebra::mysql_date_add;

impl Analyzer<'_> {
    pub(super) fn column_rules(
        &self,
        expr: &Expr,
        scope: &Scope,
    ) -> (Option<RuleRef>, Option<RuleRef>) {
        let rule = match expr {
            Expr::Nested(inner) => return self.column_rules(inner, scope),
            Expr::Cast {
                kind: CastKind::Cast | CastKind::DoubleColon,
                expr: inner,
                ..
            } => return (None, self.column_rules(inner, scope).1),
            Expr::BinaryOp { left, op, right } => {
                let date_add = matches!(self.dialect, SqlDialect::MySql(_))
                    && matches!(op, BinaryOperator::Plus | BinaryOperator::Minus)
                    && matches!(
                        (self.expr(left, scope), self.expr(right, scope)),
                        (Ok(l), Ok(r)) if mysql_date_add(op, (left, &l), (right, &r)).is_some()
                    );
                match self.binary_rule(left, op, right, scope) {
                    Ok(Some((rule, _))) if !date_add => Some(rule.explained()),
                    _ => None,
                }
            }
            Expr::UnaryOp { op, expr: inner } => match self.prefix_rule(op, inner, scope) {
                Ok(Some((rule, _))) => Some(rule.explained()),
                _ => None,
            },
            Expr::Function(func) => {
                let name = self.builtin_name(&func.name);
                let args = positional_args(&func.args);
                match self.function_rule(&name, &args, scope) {
                    Ok(Some((rule, _))) => Some(rule.explained()),
                    _ => None,
                }
            }
            _ => None,
        };
        (rule, rule)
    }
}
