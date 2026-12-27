use sqlparser::ast::{BinaryOperator, Expr, UnaryOperator, Value};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::from_sql_type;
use super::inference::{binary_rules, operand, prefix_rules, BinaryRule, Operand, RuleType};
use super::operand_types::reads_unknown;
use super::sources::Scope;
use super::type_algebra::{
    common_type, is_arithmetic, mysql_date_add, mysql_numeric_rank, numeric_rank, operand_type,
    rule_type, sqlite_numeric_rank, strip, NUMERIC_RANKS,
};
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
        let interval = matches!(left, Expr::Interval(_)) || matches!(right, Expr::Interval(_));
        if matches!(self.dialect, SqlDialect::MySql(_)) && matches!(op, Plus | Minus) && interval {
            let (l, r) = (typed(left)?, typed(right)?);
            if let Some(typed) = mysql_date_add(op, (left, &l), (right, &r)) {
                return Ok(from_sql_type(typed, self.dialect));
            }
        }
        let (rule, operands) = self.binary_lookup(left, op, right, typed)?;
        let untyped = rule.is_none_or(|rule| rule.result == RuleType::Unknown);
        if let Some((l, r)) = operands.as_ref().filter(|_| untyped && is_arithmetic(op)) {
            self.check_operands((left, l), op, (right, r), || {
                !reads_unknown(left) && !reads_unknown(right)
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
        let rank = |t: &Typed| match self.dialect {
            SqlDialect::MySql(_) => mysql_numeric_rank(t),
            SqlDialect::Sqlite => sqlite_numeric_rank(t),
            _ => operand_type(t).and_then(numeric_rank),
        };
        let promoted = |least: usize| {
            rank(&l).zip(rank(&r)).map_or(Typed::UNKNOWN, |(a, b)| {
                from_sql_type(NUMERIC_RANKS[a.max(b).max(least)][0], self.dialect)
            })
        };
        Ok(match rule.result {
            RuleType::Sql(name) => from_sql_type(name, self.dialect),
            RuleType::Any => Typed::python_only("typing.Any"),
            RuleType::Unknown => Typed::UNKNOWN,
            RuleType::Promote => promoted(0),
            RuleType::PromoteToDecimal => promoted(3),
            RuleType::PromoteLeft => rank(&l).map_or(Typed::UNKNOWN, |a| {
                from_sql_type(NUMERIC_RANKS[a][0], self.dialect)
            }),
            RuleType::Left => l,
            RuleType::Right => r,
            RuleType::Common => common_type(l, r, self.dialect).unwrap_or(Typed::UNKNOWN),
        })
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
        let rules = prefix_rules(op);
        if rules.is_empty() {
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
        prefix_rules(op).iter().find(|rule| {
            rule.applies(
                self.dialect,
                self.schema.server(),
                None,
                rule_operand(typed),
            )
        })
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

    fn binary_lookup(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        typed: OperandTyping<'_>,
    ) -> Inferred<Lookup> {
        let rules = binary_rules(op);
        if rules.is_empty() {
            return Ok((None, None));
        }
        let reads_left = rules.iter().any(BinaryRule::reads_left);
        let reads_right = rules.iter().any(BinaryRule::reads_right);
        if reads_left && reads_right || (reads_left || reads_right) && is_arithmetic(op) {
            let operands = self.rule_operands(left, op, right, typed)?;
            let (l, r) = (rule_operand(&operands.0), rule_operand(&operands.1));
            let found = rules
                .iter()
                .find(|rule| rule.applies(self.dialect, self.schema.server(), l, r));
            return Ok((found, Some(operands)));
        }
        let side = |read: bool, expr: &Expr| -> Inferred<Option<Typed>> {
            read.then(|| typed(expr)).transpose()
        };
        let (l, r) = (side(reads_left, left)?, side(reads_right, right)?);
        let (l, r) = (
            l.as_ref().and_then(rule_operand),
            r.as_ref().and_then(rule_operand),
        );
        let found = rules
            .iter()
            .find(|rule| rule.applies(self.dialect, self.schema.server(), l, r));
        Ok((found, None))
    }
}

pub(super) type OperandTyping<'t> = &'t dyn Fn(&Expr) -> Inferred<Typed>;
type RuleMatch = (&'static BinaryRule, Option<(Typed, Typed)>);
type Lookup = (Option<&'static BinaryRule>, Option<(Typed, Typed)>);

fn rule_operand(typed: &Typed) -> Option<Operand> {
    operand(typed.sql().or_else(|| rule_type(typed)))
}
