use std::path::{Path, PathBuf};
use std::sync::Arc;

use sqlty_project::Workspace;
use sqlty_python::project::Files;
use sqlty_python::types::stdlib::Version;

/// `check` reported an error, or `--check`/`--diff` found files to change.
pub const EXIT_FOUND: i32 = 1;
/// Bad usage or configuration, a missing path, a file that is not UTF-8, or a crash.
pub const EXIT_ERROR: i32 = 2;
/// `check --watch` stopped by Ctrl+C.
pub const EXIT_INTERRUPTED: i32 = 130;

/// Batches of changed paths, for `check --watch`.
pub type Changes = Box<dyn Iterator<Item = Vec<PathBuf>>>;

pub(crate) const DOCS_URL: &str = "https://sqlty.kuncar.dev/";

/// Where the command line runs: its streams, its files and the commands it may start.
pub trait Host {
    /// Write to standard output.
    fn out(&mut self, text: &str);
    /// Write to standard error.
    fn err(&mut self, text: &str);
    /// Report a warning: to Python's `logging` in the package, to standard error otherwise.
    fn warn(&mut self, message: &str);
    /// Report an error: to Python's `logging` in the package, to standard error otherwise.
    fn error(&mut self, message: &str);
    /// Where commands read sources, configs and schemas, so a host can serve files not on disk.
    fn files(&self) -> Arc<dyn Files + Send + Sync> {
        Arc::new(sqlty_project::Disk)
    }
    /// Replace the file at `path`, creating its directories; `Err` is the reason shown.
    fn write(&mut self, path: &Path, data: &[u8]) -> Result<(), String> {
        let parent = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        std::fs::write(path, data).map_err(|error| error.to_string())
    }
    /// Run `command`; whether it succeeded, and its standard error.
    fn run(&mut self, command: &[String]) -> Result<(bool, String), String> {
        let (program, args) = command.split_first().ok_or("no command")?;
        let output = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|error| error.to_string())?;
        Ok((
            output.status.success(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }
    /// The current directory, absolute.
    fn cwd(&self) -> PathBuf {
        std::env::current_dir().unwrap_or_default()
    }
    /// The variable `name`, such as `SQLTY_CONFIG_FILE`; `None` when unset or not Unicode.
    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
    /// Whether standard output is a terminal, so `--color auto` colors it.
    fn is_terminal(&self) -> bool;
    /// The Python the sources are read as.
    fn python(&self) -> Version;
    /// Where `[[tool.sqlty.functions]]` modules are also looked for: `sys.path`.
    fn extra_roots(&self) -> Vec<PathBuf>;
    /// Look for the Python environment from `directory` (`--project`) instead of the
    /// current directory; a host whose environment is its own interpreter keeps it.
    fn find_environment_from(&mut self, _directory: &Path) {}
    /// Read sources as the environment at `path` (`--python`, or `python` in the
    /// configuration, as `chosen_by` says): an interpreter, a virtual environment or a
    /// `sys.prefix` directory.
    fn use_environment(&mut self, path: &Path, chosen_by: &'static str) -> Result<(), String>;
    /// The interpreter of the environment the sources are read as, and what chose it.
    fn environment(&self) -> (PathBuf, &'static str);
    /// The version `sqlty version` prints and SARIF logs name as the tool's.
    fn version(&self) -> String;
    /// How sqlty is installed, for `sqlty version`: `native` (the binary) or `wheel` (the package).
    fn distribution(&self) -> &'static str;
    /// Whether the process ends after the command, so freeing its memory only delays the exit.
    fn exits(&self) -> bool {
        false
    }
    /// Write out what [`Host::out`] buffered, before `check --watch` waits for changes.
    fn flush(&mut self) {}
    /// The batches of paths changed under `roots`, for `check --watch`; the iterator ends
    /// on Ctrl+C.
    fn watch(&mut self, roots: &[PathBuf]) -> Result<Changes, String>;
}

pub(crate) fn warn_all(host: &mut dyn Host, workspace: &Workspace) {
    for warning in workspace.warnings() {
        host.warn(&warning);
    }
}

pub(crate) fn report_unreadable(host: &mut dyn Host, workspace: &Workspace) {
    for (path, why) in workspace.unreadable() {
        host.error(&format!("{}: not UTF-8 ({why}); skipped", path.display()));
    }
}
