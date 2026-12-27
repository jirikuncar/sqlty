use std::hash::{BuildHasher, Hash, Hasher};

use foldhash::quality::FixedState;
use rustc_hash::FxHasher;

use sqlparser::ast::Expr;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct ExprKey(u64, u64);

impl ExprKey {
    pub(super) fn of(expr: &Expr) -> Self {
        Self::fold(expr, |_| {})
    }

    pub(super) fn chain(expr: &Expr) -> Vec<Self> {
        let mut keys = Vec::new();
        Self::fold(expr, |key| keys.push(key));
        keys.reverse();
        keys
    }

    fn fold(expr: &Expr, mut each: impl FnMut(Self)) -> Self {
        let mut operations = Vec::new();
        let mut first = expr;
        while let Expr::BinaryOp { left, op, right } = first {
            operations.push((op, right));
            first = left;
        }
        let mut key = Self::hash(first);
        for operation in operations.into_iter().rev() {
            key = Self::hash(&(key, operation));
            each(key);
        }
        key
    }

    fn hash(value: &impl Hash) -> Self {
        let mut fast = FxHasher::default();
        value.hash(&mut fast);
        ExprKey(fast.finish(), FixedState::default().hash_one(value))
    }
}
