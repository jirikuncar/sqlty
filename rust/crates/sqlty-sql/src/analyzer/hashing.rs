use std::hash::{BuildHasher, Hash, Hasher};

use foldhash::quality::FixedState;
use rustc_hash::FxHasher;

use sqlparser::ast::Expr;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct ExprKey(u64, u64);

impl ExprKey {
    pub(super) fn of(expr: &Expr) -> Self {
        let mut fast = FxHasher::default();
        expr.hash(&mut fast);
        ExprKey(fast.finish(), FixedState::default().hash_one(expr))
    }
}
