//! What finding helper calls reads of a module: a pattern of the helper names, and the
//! lines a scope spans with its decorators, to tell which scopes mention one.

use std::sync::{Arc, Mutex};

use regex::Regex;
use ruff_text_size::{Ranged, TextRange};

use crate::scopes::{Lines, Node};

pub(crate) fn mentions(names: &[String]) -> Option<Arc<Regex>> {
    type Last = Option<(Vec<String>, Option<Arc<Regex>>)>;
    static LAST: Mutex<Last> = Mutex::new(None);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((known, pattern)) = last.as_ref() {
        if known == names {
            return pattern.clone();
        }
    }
    let escaped: Vec<String> = names.iter().map(|name| regex::escape(name)).collect();
    let pattern = Regex::new(&format!(r"\b(?:{})\b", escaped.join("|")))
        .ok()
        .map(Arc::new);
    *last = Some((names.to_vec(), pattern.clone()));
    pattern
}

pub(crate) fn region(node: Node<'_>, lines: &Lines, len: usize) -> Option<(usize, usize)> {
    let (range, decorator): (TextRange, Option<TextRange>) = match node {
        Node::Function(function) => (
            function.range(),
            function.decorator_list.first().map(Ranged::range),
        ),
        Node::Class(class) => (
            class.range(),
            class.decorator_list.first().map(Ranged::range),
        ),
        Node::Module => return None,
    };
    let start = decorator.map_or(range.start(), |d| d.start().min(range.start()));
    let first = lines.line(start.to_usize());
    let last = lines.line(range.end().to_usize().saturating_sub(1));
    Some((lines.start(first, len), lines.start(last + 1, len)))
}
