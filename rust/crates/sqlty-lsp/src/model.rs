use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One diagnostic of a buffer, with byte offsets into its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// The lint rule, as in `# sqlty: ignore[rule]`.
    pub rule: String,
    /// What is wrong.
    pub message: String,
    /// `error` fails `sqlty check`; `warn` does not.
    pub severity: Severity,
    /// The first byte of what the diagnostic is about.
    pub start: usize,
    /// The byte after the last.
    pub end: usize,
    /// The edits of the fix, with the imports they need; empty when none applies.
    pub fix: Vec<Edit>,
    /// The check it comes from, when that is not `sqlty check`.
    pub source: Option<String>,
    /// Other places of the buffer it is about, sent as `relatedInformation`.
    pub related: Vec<Related>,
}

/// A place of the buffer a [`Diagnostic`] points at besides its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Related {
    /// The first byte.
    pub start: usize,
    /// The byte after the last.
    pub end: usize,
    /// What is there.
    pub message: String,
}

/// How a rule is configured to report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// `error`: fails `sqlty check`.
    Error,
    /// `warn`: printed, does not fail.
    Warning,
}

/// Replace the bytes `start..end` with `replacement`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The first byte replaced.
    pub start: usize,
    /// The byte after the last replaced.
    pub end: usize,
    /// The new text.
    pub replacement: String,
}

/// What completion, hover, go to definition and highlighting read of a project for a
/// buffer, as its last check left it: the schema, how the file is read, and where its
/// helper calls pass a query.
#[derive(Clone)]
pub struct CompletionContext {
    /// The schema the buffer is checked against, shared: a reload swaps it.
    pub schema: Option<sqlty_sql::analyzer::Schema>,
    /// The SQL dialect.
    pub dialect: String,
    /// `[tool.sqlty] import-style`, which names the wrapper.
    pub import_style: Option<String>,
    /// Byte offsets, in the text last checked, of the string literals helper calls pass
    /// as their query.
    pub helper_starts: Vec<usize>,
    /// The SQL `schema` was loaded from, which go to definition reads names in.
    pub schema_sql: Option<Arc<str>>,
    /// Each file of `schema_sql`, and where it starts in it.
    pub schema_files: Vec<(PathBuf, usize)>,
    /// How the buffer names its queries, when it is a `.sql` query file; `None` for Python.
    pub query_format: Option<sqlty_python::queries::Format>,
}

/// The checks of one project, as `sqlty check ROOT` would run them on its buffers.
pub trait Workspace {
    /// Diagnostics of `text`, the buffer of the file `path`.
    fn check(&mut self, path: &Path, text: &str) -> Result<Vec<Diagnostic>, String>;
    /// `text` as `sqlty check --fix` would write it.
    fn fix(&mut self, path: &Path, text: &str) -> Result<String, String>;
    /// `text` as `sqlty format` would write it.
    fn format(&mut self, path: &Path, text: &str) -> Result<String, String>;
    /// `text` as `sqlty rewrite` would write it.
    fn rewrite(&mut self, path: &Path, text: &str) -> Result<String, String>;
    /// `text` as `sqlty strip` would write it.
    fn strip(&mut self, path: &Path, text: &str) -> Result<String, String>;
    /// Diagnostics by file that do not depend on the buffers: what the baseline's queries
    /// get against this schema. Asked once, after the workspace loads.
    fn breaking(&mut self) -> Result<Vec<(PathBuf, Vec<Diagnostic>)>, String> {
        Ok(Vec::new())
    }
    /// What completion, hover, go to definition and highlighting in the buffer of `path`
    /// read, after [`Workspace::check`] read it; `None` offers none of them.
    fn completion(&mut self, _path: &Path) -> Option<CompletionContext> {
        None
    }
}
