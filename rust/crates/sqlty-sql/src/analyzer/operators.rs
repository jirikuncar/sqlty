use sqlparser::ast::{BinaryOperator, Expr, UnaryOperator, Value};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::from_sql_type;
use super::functions::is_untyped;
use super::inference::{operand, prefix_symbol, symbol, BinaryRule, Operand, RuleType};
use super::operand_types::untyped_string;
use super::sources::Scope;
use super::type_algebra::{is_arithmetic, mysql_date_add, rule_type, ruled, strip};
use super::typed::Typed;
use super::Inferred;

impl Analyzer<'_> {
    pub(super) fn binary_op(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        scope: &Scope,
    ) -> Inferred<Typed> {
        self.binary_op_by(left, op, right, &|expr| self.expr(expr, scope))
    }

    pub(super) fn binary_op_by(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        typed: OperandTyping<'_>,
    ) -> Inferred<Typed> {
        use BinaryOperator::*;
        let started = self.unknown_reads.start();
        let interval = matches!(left, Expr::Interval(_)) || matches!(right, Expr::Interval(_));
        if matches!(self.dialect, SqlDialect::MySql(_)) && matches!(op, Plus | Minus) && interval {
            let (l, r) = (typed(left)?, typed(right)?);
            if let Some(typed) = mysql_date_add(op, (left, &l), (right, &r)) {
                return Ok(from_sql_type(typed, self.dialect));
            }
        }
        let (rule, operands) = self.binary_lookup(left, op, right, typed)?;
        let untyped = rule.is_none_or(|rule| rule.result == RuleType::Unknown)
            || [left, right]
                .into_iter()
                .any(|side| untyped_string(side).is_some());
        if let Some((l, r)) = operands.as_ref().filter(|_| untyped && is_arithmetic(op)) {
            self.check_operands((left, l), op, (right, r), || {
                !self.unknown_reads.within(left, started)
                    && !self.unknown_reads.within(right, started)
            });
        }
        let Some(rule) = rule else {
            return Ok(Typed::UNKNOWN);
        };
        let reads = !matches!(
            rule.result,
            RuleType::Sql(_) | RuleType::Any | RuleType::Unknown
        );
        let (l, r) = match operands {
            Some(operands) => operands,
            None if reads => self.rule_operands(left, op, right, typed)?,
            None => (Typed::UNKNOWN, Typed::UNKNOWN),
        };
        Ok(ruled(rule.result, l, r, self.dialect))
    }

    pub(super) fn prefix_op(
        &self,
        op: &UnaryOperator,
        operand: &Expr,
        scope: &Scope,
    ) -> Inferred<Typed> {
        Ok(match self.prefix_rule(op, operand, scope)? {
            Some((rule, typed)) => self.prefixed(rule, typed),
            None => Typed::UNKNOWN,
        })
    }

    pub(super) fn prefixed(&self, rule: &BinaryRule, typed: Typed) -> Typed {
        let RuleType::Sql(name) = rule.result else {
            return strip(typed, self.dialect);
        };
        from_sql_type(name, self.dialect)
    }

    pub(super) fn prefix_rule(
        &self,
        op: &UnaryOperator,
        operand: &Expr,
        scope: &Scope,
    ) -> Inferred<Option<(&'static BinaryRule, Typed)>> {
        if prefix_symbol(op).is_none() {
            return Ok(None);
        }
        let typed = self.expr(operand, scope)?;
        Ok(self.prefix_rule_of(op, &typed).map(|rule| (rule, typed)))
    }

    pub(super) fn prefix_rule_of(
        &self,
        op: &UnaryOperator,
        typed: &Typed,
    ) -> Option<&'static BinaryRule> {
        let server = (self.dialect, self.schema.server());
        prefix_symbol(op)?.rule(server, None, rule_operand(typed))
    }

    fn rule_operands(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        typed: OperandTyping<'_>,
    ) -> Inferred<(Typed, Typed)> {
        let (l, r) = (typed(left)?, typed(right)?);
        if !is_arithmetic(op) {
            return Ok((l, r));
        }
        let wild = |expr: &Expr| matches!(expr, Expr::Value(v) if matches!(v.value, Value::Null | Value::Placeholder(_)));
        Ok(match (wild(left), wild(right)) {
            (true, false) => (r.clone(), r),
            (false, true) => (l.clone(), l),
            _ => (l, r),
        })
    }

    pub(super) fn binary_rule(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        scope: &Scope,
    ) -> Inferred<Option<RuleMatch>> {
        self.binary_rule_by(left, op, right, &|expr| self.expr(expr, scope))
    }

    pub(super) fn binary_rule_by(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        typed: OperandTyping<'_>,
    ) -> Inferred<Option<RuleMatch>> {
        let (rule, operands) = self.binary_lookup(left, op, right, typed)?;
        Ok(rule.map(|rule| (rule, operands)))
    }

    pub(super) fn beside_untyped(
        &self,
        op: &BinaryOperator,
        typed: &Typed,
        left: bool,
    ) -> Option<(&'static BinaryRule, Typed)> {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) {
            return None;
        }
        let server = (self.dialect, self.schema.server());
        let preferred = preferred_operand(op, typed).map(|sql| from_sql_type(sql, self.dialect));
        std::iter::once(typed.clone())
            .chain(preferred)
            .find_map(|read| {
                let (l, r) = match left {
                    true => (rule_operand(&read), rule_operand(typed)),
                    false => (rule_operand(typed), rule_operand(&read)),
                };
                let rule = symbol(op)?.rule(server, l, r)?;
                (rule.result != RuleType::Unknown).then_some((rule, read))
            })
    }

    fn binary_lookup(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        typed: OperandTyping<'_>,
    ) -> Inferred<Lookup> {
        let Some(symbol) = symbol(op) else {
            return Ok((None, None));
        };
        let (reads_left, reads_right) = (symbol.reads_left, symbol.reads_right);
        let server = (self.dialect, self.schema.server());
        if reads_left && reads_right || (reads_left || reads_right) && is_arithmetic(op) {
            let operands = self.rule_operands(left, op, right, typed)?;
            let beside = match (is_untyped(left), is_untyped(right)) {
                (true, false) => self
                    .beside_untyped(op, &operands.1, true)
                    .map(|(rule, read)| (rule, (read, operands.1.clone()))),
                (false, true) => self
                    .beside_untyped(op, &operands.0, false)
                    .map(|(rule, read)| (rule, (operands.0.clone(), read))),
                _ => None,
            };
            if let Some((rule, operands)) = beside {
                return Ok((Some(rule), Some(operands)));
            }
            let (l, r) = (rule_operand(&operands.0), rule_operand(&operands.1));
            return Ok((symbol.rule(server, l, r), Some(operands)));
        }
        let side = |read: bool, expr: &Expr| -> Inferred<Option<Typed>> {
            read.then(|| typed(expr)).transpose()
        };
        let (l, r) = (side(reads_left, left)?, side(reads_right, right)?);
        let (l, r) = (
            l.as_ref().and_then(rule_operand),
            r.as_ref().and_then(rule_operand),
        );
        Ok((symbol.rule(server, l, r), None))
    }
}

pub(super) fn takes_other_type(op: &BinaryOperator) -> bool {
    use BinaryOperator::*;
    matches!(
        op,
        StringConcat
            | BitwiseAnd
            | BitwiseOr
            | PGBitwiseXor
            | PGBitwiseShiftLeft
            | PGBitwiseShiftRight
    )
}

fn preferred_operand(op: &BinaryOperator, other: &Typed) -> Option<&'static str> {
    use BinaryOperator::*;
    match (op, other.sql()) {
        (StringConcat, _) => Some("TEXT"),
        (PGBitwiseShiftLeft | PGBitwiseShiftRight, _) => Some("INT"),
        (Multiply | Divide, _) => Some("DOUBLE"),
        (Plus, Some("DATE")) => None,
        (Plus, _) | (Minus, Some("TIMETZ")) => Some("INTERVAL"),
        _ => None,
    }
}

pub(super) type OperandTyping<'t> = &'t dyn Fn(&Expr) -> Inferred<Typed>;
type RuleMatch = (&'static BinaryRule, Option<(Typed, Typed)>);
type Lookup = (Option<&'static BinaryRule>, Option<(Typed, Typed)>);

pub(super) fn rule_operand(typed: &Typed) -> Option<Operand> {
    operand(typed.sql().or_else(|| rule_type(typed)))
}
