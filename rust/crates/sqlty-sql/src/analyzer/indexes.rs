use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, BinaryOperator, Expr, Join, JoinConstraint, JoinOperator, Select, Spanned,
    Value,
};

use super::ast::conjuncts;
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::sources::{join_constraint, table_source, Scope};
use crate::catalog::{Index, IndexMethod};
use crate::diagnostics::{NameDiagnostic, Rule};

struct ColumnAt {
    reference: String,
    table: String,
    column: String,
}

struct Branch {
    columns: Vec<ColumnAt>,
    probes: Vec<usize>,
}

impl Analyzer<'_> {
    pub(super) fn check_leading_wildcard(&self, expr: &Expr, scope: &Scope) {
        let (Expr::Like {
            negated: false,
            any: false,
            expr: subject,
            pattern,
            ..
        }
        | Expr::ILike {
            negated: false,
            any: false,
            expr: subject,
            pattern,
            ..
        }) = expr
        else {
            return;
        };
        if self.dialect != SqlDialect::Postgres || !self.diag.enabled() {
            return;
        }
        let Some(wildcard) = leading_wildcard(pattern) else {
            return;
        };
        let Some((found, column)) = self.locate_table_column(subject, scope) else {
            return;
        };
        let indexes = self.schema.indexes(&found.table);
        let name = column.name.as_str();
        let leading: Vec<&Index> = indexes.iter().filter(|index| index.leads(name)).collect();
        if leading.is_empty()
            || indexes
                .iter()
                .any(|index| index.method == IndexMethod::Other && index.holds(name))
        {
            return;
        }
        let kind = match leading
            .iter()
            .any(|index| index.method == IndexMethod::BTree)
        {
            true => "B-tree",
            false => "hash",
        };
        let _at = self.diag.at(subject.span().union(&pattern.span()));
        self.diag.warn(NameDiagnostic::new(
            Rule::LeadingWildcardLike,
            format!(
                "a pattern starting with `{wildcard}` cannot use the {kind} index on `{}.{name}`, so PostgreSQL reads every row: a `pg_trgm` GIN index (`gin_trgm_ops`) serves it",
                short(&found.table)
            ),
        ));
    }

    pub(super) fn check_or_joins(&self, select: &Select, scope: &Scope) {
        if self.dialect != SqlDialect::Postgres || !self.diag.enabled() {
            return;
        }
        for join in select.from.iter().flat_map(|from| &from.joins) {
            self.check_or_join(join, scope);
        }
    }

    fn check_or_join(&self, join: &Join, scope: &Scope) {
        let Some(JoinConstraint::On(on)) = join_constraint(join) else {
            return;
        };
        let (left_inner, right_inner) = match join.join_operator {
            JoinOperator::Join(_) | JoinOperator::Inner(_) => (true, true),
            JoinOperator::Left(_) | JoinOperator::LeftOuter(_) => (false, true),
            JoinOperator::Right(_) | JoinOperator::RightOuter(_) => (true, false),
            _ => return,
        };
        let right = table_source(&join.relation, self.dialect).reference;
        let inner = |side: &String| match *side == right {
            true => right_inner,
            false => left_inner,
        };
        let parts = conjuncts(on);
        let ors: Vec<(&Expr, Vec<&Expr>)> = parts
            .iter()
            .map(|part| (*part, branches(part)))
            .filter(|(_, branches)| branches.len() > 1)
            .collect();
        if ors.is_empty()
            || parts
                .iter()
                .any(|part| self.joins_by_equality(part, &right, scope))
        {
            return;
        }
        for (part, branches) in ors {
            let Some(branches) = branches
                .iter()
                .map(|branch| self.branch(branch, scope))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let columns: Vec<&ColumnAt> = branches.iter().flat_map(|b| &b.columns).collect();
            let Some((one, two)) = pair(&columns) else {
                continue;
            };
            let sides: Vec<&ColumnAt> = [one, two]
                .iter()
                .filter(|side| inner(side))
                .filter_map(|side| columns.iter().copied().find(|c| c.reference == *side))
                .collect();
            let served = |side: &ColumnAt| {
                let indexes = self.schema.indexes(&side.table);
                branches.iter().all(|branch| {
                    let mut probes = branch.probes.iter().filter_map(|&i| branch.columns.get(i));
                    probes.any(|probe| {
                        probe.reference == side.reference
                            && indexes.iter().any(|index| index.leads(&probe.column))
                    })
                })
            };
            if sides.is_empty() || sides.iter().any(|side| served(side)) {
                continue;
            }
            let named = sides
                .iter()
                .map(|c| format!("`{}`", short(&c.table)))
                .collect::<Vec<_>>()
                .join(" or ");
            let _at = self.diag.at(part.span());
            self.diag.warn(NameDiagnostic::new(
                Rule::UnindexedOrJoin,
                format!(
                    "`OR` in this join condition leaves PostgreSQL only a nested loop, and no index of {named} serves every branch, so each row is compared with every row of the other table: index a column of each branch, or write one join per branch"
                ),
            ));
        }
    }

    fn joins_by_equality(&self, part: &Expr, right: &str, scope: &Scope) -> bool {
        let Expr::BinaryOp {
            left,
            op: BinaryOperator::Eq,
            right: other,
        } = part
        else {
            return false;
        };
        let side = |expr: &Expr| {
            let columns = self.columns_of(expr, scope).unwrap_or_default();
            let first = columns.first().map(|c| c.reference.clone());
            first.filter(|first| columns.iter().all(|c| c.reference == *first))
        };
        match (side(left), side(other)) {
            (Some(one), Some(two)) => one != two && (one == right || two == right),
            _ => false,
        }
    }

    fn branch(&self, expr: &Expr, scope: &Scope) -> Option<Branch> {
        let mut columns = Vec::new();
        let mut probes = Vec::new();
        for part in conjuncts(expr) {
            let compared = match part {
                Expr::BinaryOp {
                    left,
                    op:
                        BinaryOperator::Eq
                        | BinaryOperator::Lt
                        | BinaryOperator::LtEq
                        | BinaryOperator::Gt
                        | BinaryOperator::GtEq,
                    right,
                } => Some((left, right)),
                _ => None,
            };
            let Some((left, right)) = compared else {
                columns.extend(self.columns_of(part, scope)?);
                continue;
            };
            let (left, right) = (&**left, &**right);
            let (one, two) = (
                self.columns_of(left, scope)?,
                self.columns_of(right, scope)?,
            );
            let start = columns.len();
            for (bare, own, other, at) in [
                (left, &one, &two, start),
                (right, &two, &one, start + one.len()),
            ] {
                if matches!(bare, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
                    let fresh = own
                        .iter()
                        .enumerate()
                        .filter(|(_, probe)| other.iter().all(|c| c.reference != probe.reference));
                    probes.extend(fresh.map(|(i, _)| at + i));
                }
            }
            columns.extend(one.into_iter().chain(two));
        }
        Some(Branch { columns, probes })
    }

    fn columns_of(&self, expr: &Expr, scope: &Scope) -> Option<Vec<ColumnAt>> {
        let mut found = Vec::new();
        let walked = visit_expressions(expr, |expr| {
            if matches!(expr, Expr::Subquery(_) | Expr::Exists { .. }) {
                return ControlFlow::Break(());
            }
            if matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
                let Some((at, column)) = self.locate_table_column(expr, scope) else {
                    return ControlFlow::Break(());
                };
                found.push(ColumnAt {
                    reference: at.reference.into_owned(),
                    table: at.table.into_owned(),
                    column: column.name.clone(),
                });
            }
            ControlFlow::Continue(())
        });
        walked.is_continue().then_some(found)
    }
}

fn pair(columns: &[&ColumnAt]) -> Option<(String, String)> {
    let first = &columns.first()?.reference;
    let other = columns.iter().find(|c| c.reference != *first)?;
    columns
        .iter()
        .all(|c| c.reference == *first || c.reference == other.reference)
        .then(|| (first.clone(), other.reference.clone()))
}

fn short(table: &str) -> &str {
    table.rsplit('.').next().unwrap_or(table)
}

fn leading_wildcard(pattern: &Expr) -> Option<char> {
    match pattern {
        Expr::Nested(inner) | Expr::Cast { expr: inner, .. } => leading_wildcard(inner),
        Expr::BinaryOp {
            left,
            op: BinaryOperator::StringConcat,
            ..
        } => leading_wildcard(left),
        Expr::Value(value) => match &value.value {
            Value::SingleQuotedString(text) => {
                text.chars().next().filter(|c| matches!(c, '%' | '_'))
            }
            _ => None,
        },
        _ => None,
    }
}

fn branches(expr: &Expr) -> Vec<&Expr> {
    match expr {
        Expr::Nested(inner) => branches(inner),
        Expr::BinaryOp {
            left,
            op: BinaryOperator::Or,
            right,
        } => {
            let mut found = branches(left);
            found.extend(branches(right));
            found
        }
        _ => vec![expr],
    }
}
