use std::ops::Range;

use sqlty_rules::Rule;

/// One thing a new statement of a migration locks or breaks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The rule that fired.
    pub rule: Rule,
    /// What the statement locks or breaks, and the safe way to do it.
    pub message: String,
    /// The bytes of the statement in its file.
    pub span: Range<usize>,
    /// The edits of its file that fix it, as byte ranges and their replacements; empty
    /// when it has no fix.
    pub fix: Vec<(Range<usize>, String)>,
}
