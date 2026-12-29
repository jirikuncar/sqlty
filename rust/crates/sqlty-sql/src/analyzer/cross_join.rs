use std::collections::HashSet;
use std::ops::{ControlFlow, Range};

use sqlparser::ast::{
    visit_expressions, Expr, FunctionArg, FunctionArgExpr, InTarget, JoinConstraint, JoinOperator,
    Select, TableFactor, TableWithJoins,
};

use super::ast::conjuncts;
use super::cardinality::{On, Using};
use super::context::Analyzer;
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
            relations: Vec::new(),
            ons: Vec::new(),
            usings: Vec::new(),
            united: 0,
        };
        for table in &select.from {
            joined.add(table, Joins::Rows);
        }
        joined
            .ons
            .extend(select.selection.as_ref().map(|condition| On {
                condition,
                limits: 0..scope.len(),
            }));
        let ons = std::mem::take(&mut joined.ons);
        for conjunct in ons.iter().flat_map(|on| conjuncts(on.condition)) {
            let Some(nodes) = self.nodes(conjunct, scope) else {
                return;
            };
            for pair in nodes.windows(2) {
                joined.union(pair[0], pair[1]);
            }
        }
        if (1..scope.len()).all(|node| joined.find(node) == joined.find(0)) {
            return;
        }
        let one = self.one_row_sources(&ons, &joined.usings, scope);
        let many: Vec<usize> = (0..scope.len()).filter(|&node| !one[node]).collect();
        let Some(&first) = many.first() else {
            return;
        };
        let first = joined.find(first);
        let mut reported = HashSet::from([first]);
        for node in many {
            if !reported.insert(joined.find(node)) {
                continue;
            }
            let (factor, joins) = joined.relations[node];
            let name = match scope[node].reference.as_str() {
                "" => "a subquery".to_string(),
                reference => format!("`{reference}`"),
            };
            let meant = match joins {
                Joins::Rows => ", or write `CROSS JOIN` to mean it",
                Joins::Outer => "",
            };
            let _at = self.diag.at(written_at(factor));
            self.diag.warn(NameDiagnostic::new(
                Rule::CrossJoin,
                format!(
                    "{name} is joined by no condition, so each of its rows pairs with every row of the other tables: add one{meant}"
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

#[derive(Clone, Copy)]
enum Joins {
    Rows,
    Outer,
}

struct Joined<'q> {
    parents: Vec<usize>,
    relations: Vec<(&'q TableFactor, Joins)>,
    ons: Vec<On<'q>>,
    usings: Vec<Using<'q>>,
    united: usize,
}

impl<'q> Joined<'q> {
    fn add(&mut self, table: &'q TableWithJoins, joins: Joins) -> usize {
        let start = self.factor(&table.relation, joins);
        for join in &table.joins {
            let right = match join.join_operator {
                JoinOperator::Left(_)
                | JoinOperator::LeftOuter(_)
                | JoinOperator::Right(_)
                | JoinOperator::RightOuter(_)
                | JoinOperator::FullOuter(_) => Joins::Outer,
                _ => Joins::Rows,
            };
            let at = self.factor(&join.relation, right);
            let limits = limited(&join.join_operator, start..at, self.relations.len());
            let connected = match &join.join_operator {
                JoinOperator::CrossJoin(_)
                | JoinOperator::CrossApply
                | JoinOperator::OuterApply => true,
                operator => match super::sources::join_constraint(join) {
                    Some(JoinConstraint::On(condition)) => {
                        self.ons.push(On { condition, limits });
                        false
                    }
                    Some(JoinConstraint::Using(columns)) => {
                        self.usings.push(Using {
                            columns,
                            left: start..at,
                            right: at,
                            limits,
                        });
                        true
                    }
                    Some(JoinConstraint::UsingAlias(..) | JoinConstraint::Natural) => true,
                    _ => !matches!(operator, JoinOperator::Join(_) | JoinOperator::Inner(_)),
                },
            };
            if connected {
                self.union(start, at);
            }
        }
        start
    }

    fn factor(&mut self, factor: &'q TableFactor, joins: Joins) -> usize {
        if let TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } = factor
        {
            return self.add(table_with_joins, joins);
        }
        let node = self.relations.len();
        self.relations.push((factor, joins));
        if correlated(factor) {
            for earlier in self.united.saturating_sub(1)..node {
                self.union(earlier, node);
            }
            self.united = node + 1;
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

fn limited(operator: &JoinOperator, left: Range<usize>, end: usize) -> Range<usize> {
    match operator {
        JoinOperator::Join(_) | JoinOperator::Inner(_) | JoinOperator::StraightJoin(_) => {
            left.start..end
        }
        JoinOperator::Left(_) | JoinOperator::LeftOuter(_) => left.end..end,
        JoinOperator::Right(_) | JoinOperator::RightOuter(_) => left,
        _ => 0..0,
    }
}

pub(super) fn correlated(factor: &TableFactor) -> bool {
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

fn reads_column(expr: &Expr) -> bool {
    visit_expressions(expr, |expr| match expr {
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) | Expr::Subquery(_) => {
            ControlFlow::Break(())
        }
        _ => ControlFlow::Continue(()),
    })
    .is_break()
}
