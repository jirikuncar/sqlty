use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use rustc_hash::FxHashSet;
use sqlparser::ast::{
    DataType, Expr, SelectItem, SetExpr, Statement, Value, ValueWithSpan, Visit, Visitor,
};
use sqlparser::tokenizer::Location;

use super::context::Analyzer;
use super::expr::from_sql_type;
use super::type_algebra::{is_arithmetic, is_text};

const SENT: &str = "sqlty sent value ";

/// The SQL of a value whose type and nullability are not known.
pub const UNKNOWN_VALUE: &str = "CAST('' AS unknown)";

pub(super) fn is_unknown_type(data_type: &DataType) -> bool {
    matches!(data_type, DataType::Custom(name, _) if name.to_string().eq_ignore_ascii_case("unknown"))
}

#[derive(Clone, Default)]
pub(super) struct Accepted(Rc<RefCell<FxHashSet<Location>>>);

/// A value of `sql_type` to put in place of a placeholder, told apart by `id` in what
/// [`Parsed::accepted_values`](super::Parsed::accepted_values) answers.
pub fn sent_value(id: usize, sql_type: &str) -> String {
    format!("CAST('{SENT}{id}' AS {sql_type})")
}

fn unnested(mut expr: &Expr) -> &Expr {
    while let Expr::Nested(inner) = expr {
        expr = inner;
    }
    expr
}

fn sent(expr: &Expr) -> Option<(Location, usize)> {
    let Expr::Cast { expr, .. } = expr else {
        return None;
    };
    let Expr::Value(ValueWithSpan {
        value: Value::SingleQuotedString(text),
        span,
    }) = expr.as_ref()
    else {
        return None;
    };
    let id = text.strip_prefix(SENT)?.parse().ok()?;
    Some((span.start, id))
}

fn selected(stmt: &Statement) -> &[SelectItem] {
    let Statement::Query(query) = stmt else {
        return &[];
    };
    match query.body.as_ref() {
        SetExpr::Select(select) if !select.projection.iter().any(is_star) => &select.projection,
        _ => &[],
    }
}

fn is_star(item: &SelectItem) -> bool {
    !matches!(
        item,
        SelectItem::UnnamedExpr(_) | SelectItem::ExprWithAlias { .. }
    )
}

impl Accepted {
    pub(super) fn operand(&self, expr: &Expr) {
        let mut pending = vec![expr];
        while let Some(expr) = pending.pop().map(unnested) {
            match expr {
                Expr::BinaryOp { left, op, right } if is_arithmetic(op) => {
                    pending.extend([left.as_ref(), right.as_ref()]);
                }
                _ => self.0.borrow_mut().extend(sent(expr).map(|(at, _)| at)),
            }
        }
    }
}

struct Uses<'x, 'a> {
    analyzer: &'x Analyzer<'a>,
    accepted: &'x Accepted,
    found: Vec<(Location, usize)>,
}

impl Visitor for Uses<'_, '_> {
    type Break = ();

    fn pre_visit_expr(&mut self, expr: &Expr) -> std::ops::ControlFlow<()> {
        self.found.extend(sent(expr));
        let taken = match expr {
            Expr::IsNull(inner) | Expr::IsNotNull(inner) => Some(inner),
            Expr::Cast {
                expr: inner,
                data_type,
                ..
            } => is_text(&from_sql_type(
                &data_type.to_string(),
                self.analyzer.dialect,
            ))
            .then_some(inner),
            _ => None,
        };
        if let Some(value) = taken.map(|inner| unnested(inner)) {
            if sent(value).is_some() {
                self.accepted.operand(value);
            }
        }
        std::ops::ControlFlow::Continue(())
    }
}

impl Analyzer<'_> {
    pub(super) fn accepted_values(&mut self, stmt: &Statement) -> BTreeSet<usize> {
        let accepted = Accepted::default();
        self.accepted = Some(accepted.clone());
        let Ok(columns) = self.statement_columns(stmt, None);
        for (item, column) in selected(stmt).iter().zip(columns.unwrap_or_default()) {
            if let (
                SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. },
                Some(_),
            ) = (item, column.sql_type)
            {
                accepted.operand(expr);
            }
        }
        let mut uses = Uses {
            analyzer: self,
            accepted: &accepted,
            found: Vec::new(),
        };
        let _ = stmt.visit(&mut uses);
        let found = uses.found;
        let accepted = accepted.0.borrow();
        let refused: FxHashSet<usize> = found
            .iter()
            .filter(|(at, _)| !accepted.contains(at))
            .map(|(_, id)| *id)
            .collect();
        found
            .into_iter()
            .map(|(_, id)| id)
            .filter(|id| !refused.contains(id))
            .collect()
    }
}
