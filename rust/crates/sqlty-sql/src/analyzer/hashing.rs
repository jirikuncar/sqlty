use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rustc_hash::FxHasher;

use sqlparser::ast::Expr;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct ExprKey(u64, u64);

impl ExprKey {
    pub(super) fn of(expr: &Expr) -> Self {
        let mut fast = FxHasher::default();
        expr.hash(&mut fast);
        let mut strong = DefaultHasher::new();
        expr.hash(&mut strong);
        ExprKey(fast.finish(), strong.finish())
    }
}
