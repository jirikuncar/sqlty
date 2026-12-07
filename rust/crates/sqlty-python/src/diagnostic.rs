use std::collections::HashSet;
use std::ops::Range;

use crate::edit::Edit;
use crate::rules::{Rule, Severity};

/// One finding of a check: where it points, how loudly it reports and the edits that fix it.
#[derive(Clone, Debug)]
pub struct Diagnostic {
    /// The rule that fired.
    pub rule: Rule,
    /// What is wrong, for the user.
    pub message: String,
    /// How loudly the rule reports, as configured.
    pub severity: Severity,
    /// 1-based line of the source the diagnostic points at: where its call or string starts.
    pub line: usize,
    /// Byte range of what it is about: the row type, the query's strings, or the call.
    pub span: Range<usize>,
    /// The edits `sqlty check --fix` makes for it; empty when it has no fix.
    pub fix: Vec<Edit>,
    /// Other places it is about: the tables an ambiguous column is in.
    pub related: Vec<Related>,
}

/// A place of the source a [`Diagnostic`] points at besides its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Related {
    /// What is there, for the user.
    pub message: String,
    /// 1-based line of the source it starts on.
    pub line: usize,
    /// Its byte range in the source.
    pub span: Range<usize>,
}

/// `(module, row type, field)`.
pub type FieldKey = (Option<String>, String, String);

/// A diagnostic, and the field a `redundant-optional` one is about.
///
/// `redundant-optional` is a question about a row type, not a query: a field is redundant
/// only when no query that loads the type can return NULL for it, so a run drops the
/// reports whose field another query needs `| None` for (see [`Found::needed`]).
#[derive(Debug)]
pub struct Reported {
    pub diagnostic: Diagnostic,
    pub redundant: Option<FieldKey>,
}

/// What [`crate::rows::check`] found in a module.
#[derive(Debug, Default)]
pub struct Found {
    /// The diagnostics, by line.
    pub diagnostics: Vec<Reported>,
    /// The fields some query of the module needs `| None` for.
    pub needed: HashSet<FieldKey>,
}
