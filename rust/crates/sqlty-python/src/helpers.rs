//! What finding helper calls reads of a module: a pattern of the helper names, and the
//! lines a scope spans with its decorators, to tell which scopes mention one.

use std::sync::{Arc, Mutex};

use ruff_text_size::{Ranged, TextRange};
use sqlty_sql::Words;

use crate::scopes::{Lines, Node};

pub(crate) fn mentions(names: &[&str]) -> Arc<Words> {
    type Last = Option<(Vec<String>, Arc<Words>)>;
    static LAST: Mutex<Last> = Mutex::new(None);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((known, pattern)) = last.as_ref() {
        if known == names {
            return Arc::clone(pattern);
        }
    }
    let pattern = Arc::new(Words::new(names.iter().copied()));
    *last = Some((
        names.iter().map(ToString::to_string).collect(),
        Arc::clone(&pattern),
    ));
    pattern
}

pub(crate) fn region(node: Option<Node<'_>>, lines: &Lines, len: usize) -> Option<(usize, usize)> {
    let (range, decorator): (TextRange, Option<TextRange>) = match node? {
        Node::Function(function) => (
            function.range(),
            function.decorator_list.first().map(Ranged::range),
        ),
        Node::Class(class) => (
            class.range(),
            class.decorator_list.first().map(Ranged::range),
        ),
    };
    let start = decorator.map_or(range.start(), |d| d.start().min(range.start()));
    let first = lines.line(start.to_usize());
    let last = lines.line(range.end().to_usize().saturating_sub(1));
    Some((lines.start(first, len), lines.start(last + 1, len)))
}
