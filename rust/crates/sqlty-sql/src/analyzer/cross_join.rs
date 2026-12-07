use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, Expr, FunctionArg, FunctionArgExpr, GroupByExpr, InTarget, JoinConstraint,
    JoinOperator, Query, Select, SelectItem, SetExpr, TableFactor, TableWithJoins,
};

use super::ast::conjuncts;
use super::context::Analyzer;
use super::grouping::has_aggregate;
use super::sources::{written_at, Scope, Table};
use crate::diagnostics::{NameDiagnostic, Rule};

impl Analyzer<'_> {
    pub(super) fn check_cross_join(&self, select: &Select, scope: &Scope) {
        if !self.diag.enabled()
            || scope.len() < 2
            || scope.iter().enumerate().any(|(at, source)| {
                source.table == Table::ExtraSources
                    || scope.position(&source.reference) != Some(at)
                    || source.table.named().is_some_and(|table| {
                        self.judges_names()
                            && !self.knows_table(table)
                            && !self.schema.defines(table)
                    })
            })
        {
            return;
        }
        let mut joined = Joined {
            parents: (0..scope.len()).collect(),
            single: Vec::new(),
            factors: Vec::new(),
            conditions: select.selection.iter().collect(),
        };
        for table in &select.from {
            joined.add(table);
        }
        for condition in std::mem::take(&mut joined.conditions) {
            for conjunct in conjuncts(condition) {
                let Some(nodes) = self.nodes(conjunct, scope) else {
                    return;
                };
                for pair in nodes.windows(2) {
                    joined.union(pair[0], pair[1]);
                }
            }
        }
        let one_row = |node: usize| {
            joined.single.contains(&node)
                || scope[node]
                    .table
                    .named()
                    .and_then(|table| self.virtuals.key(table))
                    .is_some_and(<[String]>::is_empty)
        };
        let many: Vec<usize> = (0..scope.len()).filter(|&node| !one_row(node)).collect();
        let Some(&first) = many.first() else {
            return;
        };
        let first = joined.find(first);
        let mut reported = Vec::new();
        for node in many {
            let root = joined.find(node);
            if root == first || reported.contains(&root) {
                continue;
            }
            let factor = joined.factors[node];
            reported.push(root);
            let name = match scope[node].reference.as_str() {
                "" => "a subquery".to_string(),
                reference => format!("`{reference}`"),
            };
            let _at = self.diag.at(written_at(factor));
            self.diag.warn(NameDiagnostic::new(
                Rule::CrossJoin,
                format!(
                    "{name} is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
                ),
            ));
        }
    }

    fn nodes(&self, conjunct: &Expr, scope: &Scope) -> Option<Vec<usize>> {
        let mut nodes = Vec::new();
        let found = visit_expressions(conjunct, |expr| {
            if let Expr::Subquery(_)
            | Expr::Exists { .. }
            | Expr::In {
                target: InTarget::Subquery(_),
                ..
            } = expr
            {
                return ControlFlow::Break(());
            }
            if matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
                let node = self
                    .locate_column(expr, scope)
                    .and_then(|(reference, _, _)| scope.position(&reference));
                match node {
                    Some(node) => nodes.push(node),
                    None => return ControlFlow::Break(()),
                }
            }
            ControlFlow::Continue(())
        });
        found.is_continue().then_some(nodes)
    }
}

struct Joined<'q> {
    parents: Vec<usize>,
    single: Vec<usize>,
    factors: Vec<&'q TableFactor>,
    conditions: Vec<&'q Expr>,
}

impl<'q> Joined<'q> {
    fn add(&mut self, table: &'q TableWithJoins) -> usize {
        let start = self.factor(&table.relation);
        for join in &table.joins {
            let at = self.factor(&join.relation);
            let connected = match &join.join_operator {
                JoinOperator::CrossJoin(_)
                | JoinOperator::CrossApply
                | JoinOperator::OuterApply => true,
                operator => match super::sources::join_constraint(join) {
                    Some(JoinConstraint::On(on)) => {
                        self.conditions.push(on);
                        false
                    }
                    Some(JoinConstraint::Using(_) | JoinConstraint::UsingAlias(..)) => true,
                    Some(JoinConstraint::Natural) => true,
                    _ => !matches!(operator, JoinOperator::Join(_) | JoinOperator::Inner(_)),
                },
            };
            if connected {
                self.union(start, at);
            }
        }
        start
    }

    fn factor(&mut self, factor: &'q TableFactor) -> usize {
        if let TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } = factor
        {
            return self.add(table_with_joins);
        }
        let node = self.factors.len();
        self.factors.push(factor);
        if correlated(factor) {
            for earlier in 0..node {
                self.union(earlier, node);
            }
        }
        if one_row(factor) {
            self.single.push(node);
        }
        node
    }

    fn find(&mut self, node: usize) -> usize {
        let parent = self.parents[node];
        if parent == node {
            return node;
        }
        let root = self.find(parent);
        self.parents[node] = root;
        root
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.parents[a.max(b)] = a.min(b);
    }
}

fn correlated(factor: &TableFactor) -> bool {
    let reads = |arg: &FunctionArg| matches!(arg, FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) if reads_column(expr));
    match factor {
        TableFactor::Derived { lateral, .. } => *lateral,
        TableFactor::Table {
            args: Some(args), ..
        } => args.args.iter().any(reads),
        TableFactor::Function { lateral, args, .. } => *lateral || args.iter().any(reads),
        TableFactor::UNNEST { array_exprs, .. } => array_exprs.iter().any(reads_column),
        TableFactor::Table { .. } | TableFactor::NestedJoin { .. } => false,
        _ => true,
    }
}

fn one_row(factor: &TableFactor) -> bool {
    matches!(factor, TableFactor::Derived { lateral: false, subquery, .. } if single_row(subquery))
}

fn single_row(query: &Query) -> bool {
    let fetched = query.fetch.as_ref().is_some_and(|fetch| {
        matches!(&fetch.quantity, Some(Expr::Value(value)) if value.value.to_string() == "1")
    });
    let topped = matches!(query.body.as_ref(), SetExpr::Select(select) if select.top.as_ref().is_some_and(|top| top.to_string().trim() == "TOP 1"));
    let limited = fetched || topped || query.limit_clause.as_ref().is_some_and(|limit| {
        matches!(limit, sqlparser::ast::LimitClause::LimitOffset { limit: Some(Expr::Value(value)), .. } if value.value.to_string() == "1")
    });
    limited
        || match query.body.as_ref() {
            SetExpr::Select(select) => {
                select.from.is_empty()
                    || select.group_by == GroupByExpr::Expressions(Vec::new(), Vec::new())
                    && select.projection.iter().any(|item| {
                        matches!(item, SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } if has_aggregate(expr))
                    })
            }
            SetExpr::Values(values) => values.rows.len() == 1,
            _ => false,
        }
}

fn reads_column(expr: &Expr) -> bool {
    visit_expressions(expr, |expr| match expr {
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) | Expr::Subquery(_) => {
            ControlFlow::Break(())
        }
        _ => ControlFlow::Continue(()),
    })
    .is_break()
}
