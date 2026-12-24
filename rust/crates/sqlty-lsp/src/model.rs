use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use crate::editor::{Diagnostic, Edit, Related, Severity};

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
    /// Read again what changed on the disk; `false` when the workspace must be opened
    /// again instead.
    fn changed(&mut self) -> bool;
    /// Read `text`, the open buffer of the Python file `path`, in place of the disk.
    fn buffer(&mut self, _path: &Path, _text: &str) {}
    /// Read the Python file `path` from the disk again, now that its buffer is closed;
    /// whether the other buffers must be checked again.
    fn closed(&mut self, _path: &Path) -> bool {
        false
    }
    /// What completion, hover, go to definition and highlighting in the buffer of `path`
    /// read, after [`Workspace::check`] read it; `None` offers none of them.
    fn completion(&mut self, _path: &Path) -> Option<CompletionContext> {
        None
    }
}
