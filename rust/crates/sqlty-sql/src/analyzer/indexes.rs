use std::ops::ControlFlow;

use rustc_hash::FxHashSet;

use sqlparser::ast::{
    visit_expressions, BinaryOperator, Expr, InTarget, Join, JoinConstraint, JoinOperator, Select,
    Spanned, Value,
};

use super::ast::conjuncts;
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::sources::{join_constraint, reference_of, Scope};
use crate::catalog::{Index, IndexMethod};
use crate::diagnostics::{NameDiagnostic, Rule};
use crate::rule_patterns::{judged, shape, Given, INDEXED, OPEN};

#[derive(Clone)]
struct ColumnAt {
    reference: String,
    table: String,
    column: String,
}

enum Probe {
    Equal(ColumnAt),
    Null(ColumnAt),
    Expression(ColumnAt, Vec<String>),
}

impl Probe {
    fn at(&self) -> &ColumnAt {
        match self {
            Probe::Equal(at) | Probe::Null(at) | Probe::Expression(at, _) => at,
        }
    }

    fn found(&self, indexes: &[Index]) -> bool {
        indexes.iter().any(|index| match self {
            Probe::Equal(at) => index.finds(&at.column),
            Probe::Null(at) => index.method == IndexMethod::BTree && index.leads(&at.column),
            Probe::Expression(_, read) => {
                matches!(index.method, IndexMethod::BTree | IndexMethod::Hash)
                    && index.columns.first() == Some(&None)
                    && read.iter().all(|column| index.reads.contains(column))
            }
        })
    }
}

struct Branch {
    columns: Vec<ColumnAt>,
    probes: Vec<Probe>,
}

impl Analyzer<'_> {
    pub(super) fn check_indexes(&self, select: &Select, scope: &Scope) {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) || !self.diag.enabled() {
            return;
        }
        let filters = select.selection.as_ref().map(conjuncts).unwrap_or_default();
        if let [from] = select.from.as_slice() {
            if from.joins.is_empty() {
                for part in &filters {
                    self.check_leading_wildcard(part, &filters, scope);
                }
            }
        }
        for join in select.from.iter().flat_map(|from| &from.joins) {
            self.check_or_join(join, &filters, scope);
        }
    }

    fn check_leading_wildcard(&self, expr: &Expr, filters: &[&Expr], scope: &Scope) {
        let (Expr::Like {
            negated: false,
            any: false,
            expr: subject,
            pattern,
            escape_char: None,
        }
        | Expr::ILike {
            negated: false,
            any: false,
            expr: subject,
            pattern,
            escape_char: None,
        }) = expr
        else {
            return;
        };
        let Some(wildcard) = leading_wildcard(pattern) else {
            return;
        };
        let Some((found, column)) = self.locate_table_column(subject, scope) else {
            return;
        };
        let indexes = self.schema.indexes(&found.table);
        let name = column.name.as_str();
        let leading: Vec<&Index> = indexes.iter().filter(|index| index.leads(name)).collect();
        let other = |index: &Index| {
            matches!(index.method, IndexMethod::Trigram | IndexMethod::Other) && index.holds(name)
        };
        let probed = || {
            filters
                .iter()
                .filter(|part| !std::ptr::eq(**part, expr))
                .any(|part| {
                    self.columns_of(part, scope).is_none_or(|columns| {
                        let held = |c: &ColumnAt| indexes.iter().any(|i| i.holds(&c.column));
                        columns.iter().any(held)
                    })
                })
        };
        if leading.is_empty() || indexes.iter().any(other) || probed() {
            return;
        }
        let kind = match leading
            .iter()
            .any(|index| index.method == IndexMethod::BTree)
        {
            true => "B-tree",
            false => "hash",
        };
        let shape = match expr {
            Expr::ILike { .. } => shape!["condition" "" "ilike" ""],
            _ => shape!["condition" "" "like" ""],
        };
        let named = || [format!("{}.{name}", short(&found.table))];
        let given = |value, text: &mut String| match value {
            Given::Wildcard => text.push(wildcard),
            _ => text.push_str(kind),
        };
        let _at = self.diag.at(subject.span().union(&pattern.span()));
        let found = judged(&shape, INDEXED | OPEN, named, &given).into_iter();
        found.for_each(|found| {
            self.diag.warn(NameDiagnostic::matched(found));
        });
    }

    fn check_or_join(&self, join: &Join, filters: &[&Expr], scope: &Scope) {
        let Some(JoinConstraint::On(on)) = join_constraint(join) else {
            return;
        };
        let (left_inner, right_inner) = match join.join_operator {
            JoinOperator::Join(_) | JoinOperator::Inner(_) => (true, true),
            JoinOperator::Left(_) | JoinOperator::LeftOuter(_) => (false, true),
            JoinOperator::Right(_) | JoinOperator::RightOuter(_) => (true, false),
            _ => return,
        };
        let mut parts = conjuncts(on);
        if left_inner && right_inner {
            parts.extend(filters);
        }
        let ors: Vec<(&Expr, Vec<&Expr>)> = parts
            .iter()
            .filter(|part| is_or(part))
            .map(|part| {
                let mut seen = FxHashSet::default();
                let mut found = branches(part);
                found.retain(|branch| seen.insert(*branch));
                (*part, found)
            })
            .filter(|(_, branches)| branches.len() > 1)
            .collect();
        if ors.is_empty() {
            return;
        }
        let right = reference_of(&join.relation);
        let inner = |side: &String| match *side == right {
            true => right_inner,
            false => left_inner,
        };
        if (parts.iter())
            .any(|part| self.joins_by_equality(part, &right, scope) || self.pins(part, scope))
        {
            return;
        }
        let mut unserved = Vec::new();
        for (part, branches) in ors {
            let Some(branches) = branches
                .iter()
                .map(|branch| self.branch(branch, scope))
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            let columns: Vec<&ColumnAt> = branches.iter().flat_map(|b| &b.columns).collect();
            let Some((one, two)) =
                pair(&columns).filter(|(one, two)| *one == right || *two == right)
            else {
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
                    branch
                        .probes
                        .iter()
                        .any(|probe| probe.at().reference == side.reference && probe.found(indexes))
                })
            };
            if sides.is_empty() || sides.iter().any(|side| served(side)) {
                return;
            }
            let named = sides
                .iter()
                .map(|c| format!("`{}`", short(&c.table)))
                .collect::<Vec<_>>()
                .join(" or ");
            unserved.push((part, named));
        }
        for (part, named) in unserved {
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

    fn pins(&self, part: &Expr, scope: &Scope) -> bool {
        let Expr::BinaryOp {
            left,
            op: BinaryOperator::Eq,
            right,
        } = part
        else {
            return false;
        };
        [(left, right), (right, left)]
            .into_iter()
            .any(|(bare, other)| {
                let constant = self.columns_of(other, scope).is_some_and(|c| c.is_empty());
                constant
                    && matches!(**bare, Expr::Identifier(_) | Expr::CompoundIdentifier(_))
                    && self.columns_of(bare, scope).is_some_and(|columns| {
                        columns.iter().any(|c| {
                            let indexes = self.schema.indexes(&c.table);
                            indexes.iter().any(|index| index.finds(&c.column))
                        })
                    })
            })
    }

    fn branch(&self, expr: &Expr, scope: &Scope) -> Option<Branch> {
        let mut columns = Vec::new();
        let mut probes = Vec::new();
        for part in conjuncts(expr) {
            match part {
                Expr::BinaryOp {
                    left,
                    op: BinaryOperator::Eq,
                    right,
                } => {
                    let (one, two) = (
                        self.columns_of(left, scope)?,
                        self.columns_of(right, scope)?,
                    );
                    probes.extend(probe(left, &one, &two));
                    probes.extend(probe(right, &two, &one));
                    columns.extend(one.into_iter().chain(two));
                }
                Expr::In {
                    expr: tested,
                    target: InTarget::List(list),
                    negated: false,
                    ..
                } => {
                    let own = self.columns_of(tested, scope)?;
                    let mut other = Vec::new();
                    for item in list {
                        other.extend(self.columns_of(item, scope)?);
                    }
                    probes.extend(
                        probe(tested, &own, &other).filter(|p| matches!(p, Probe::Equal(_))),
                    );
                    columns.extend(own.into_iter().chain(other));
                }
                Expr::IsNull(tested) => {
                    let own = self.columns_of(tested, scope)?;
                    if matches!(**tested, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
                        probes.extend(own.first().cloned().map(Probe::Null));
                    }
                    columns.extend(own);
                }
                _ => columns.extend(self.columns_of(part, scope)?),
            }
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

fn probe(operand: &Expr, own: &[ColumnAt], other: &[ColumnAt]) -> Option<Probe> {
    let first = own.first()?;
    let one_table = own.iter().all(|c| c.reference == first.reference);
    if !one_table || other.iter().any(|c| c.reference == first.reference) {
        return None;
    }
    Some(match operand {
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) => Probe::Equal(first.clone()),
        _ => Probe::Expression(
            first.clone(),
            own.iter().map(|c| c.column.clone()).collect(),
        ),
    })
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
            Value::SingleQuotedString(text) | Value::EscapedStringLiteral(text) => {
                text.chars().next().filter(|c| matches!(c, '%' | '_'))
            }
            Value::DollarQuotedString(text) => {
                text.value.chars().next().filter(|c| matches!(c, '%' | '_'))
            }
            _ => None,
        },
        _ => None,
    }
}

fn is_or(expr: &Expr) -> bool {
    match expr {
        Expr::Nested(inner) => is_or(inner),
        Expr::BinaryOp { op, .. } => *op == BinaryOperator::Or,
        _ => false,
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
