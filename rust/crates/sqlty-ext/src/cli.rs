use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pyo3::prelude::*;
use sqlty_python::project::Files;
use sqlty_python::types::stdlib::Version;

/// Run `sqlty ARGS...` (`args[0]` is the program); the exit code.
#[pyfunction]
#[pyo3(signature = (args, exits=false))]
pub(crate) fn cli(py: Python<'_>, args: Vec<OsString>, exits: bool) -> PyResult<i32> {
    let sys = py.import("sys")?;
    let info = sys.getattr("version_info")?;
    let mut host = PyHost {
        python: (
            info.getattr("major")?.extract()?,
            info.getattr("minor")?.extract()?,
        ),
        extra_roots: sys.getattr("path")?.extract()?,
        interpreter: sys.getattr("executable")?.extract()?,
        chosen_by: "running",
        error: None,
        exits,
    };
    let code = py.detach(|| sqlty_cli::run(args, &mut host));
    match host.error {
        Some(error) => Err(error),
        None => Ok(code),
    }
}

type Reference = (String, String, Vec<(String, String)>);

/// The root and each command of `sqlty`.
#[pyfunction]
pub(crate) fn cli_reference() -> Vec<Reference> {
    sqlty_cli::reference()
        .into_iter()
        .map(|command| (command.name, command.usage, command.options))
        .collect()
}

/// Write the coverage profile of an instrumented build, which `os._exit` would skip.
#[pyfunction]
pub(crate) fn write_profile() {
    #[cfg(coverage_nightly)]
    // SAFETY: the profiling runtime of `-Cinstrument-coverage` defines it.
    unsafe {
        __llvm_profile_write_file();
    }
}

#[cfg(coverage_nightly)]
unsafe extern "C" {
    fn __llvm_profile_write_file() -> i32;
}

struct PyHost {
    python: Version,
    extra_roots: Vec<PathBuf>,
    interpreter: PathBuf,
    chosen_by: &'static str,
    error: Option<PyErr>,
    exits: bool,
}

impl PyHost {
    fn call(&mut self, f: impl FnOnce(Python<'_>) -> PyResult<()>) {
        if self.error.is_none() {
            self.error = Python::attach(f).err();
        }
    }

    fn stream(&mut self, name: &str, text: &str) {
        self.call(|py| {
            py.import("sys")?
                .getattr(name)?
                .call_method1("write", (text,))?;
            Ok(())
        });
    }

    fn log(&mut self, level: &str, message: &str) {
        self.call(|py| {
            let logger = py
                .import("logging")?
                .call_method1("getLogger", ("sqlty._cli",))?;
            logger.call_method1(level, ("%s", message))?;
            Ok(())
        });
    }
}

impl sqlty_cli::Host for PyHost {
    fn out(&mut self, text: &str) {
        self.stream("stdout", text);
    }

    fn flush(&mut self) {
        self.call(|py| {
            py.import("sys")?.getattr("stdout")?.call_method0("flush")?;
            Ok(())
        });
    }

    fn watch(&mut self, roots: &[PathBuf]) -> Result<sqlty_cli::Changes, String> {
        let interrupted = || Python::attach(|py| py.check_signals().is_err());
        sqlty_cli::FileChanges::new(roots, Box::new(interrupted))
            .map(|changes| Box::new(changes) as sqlty_cli::Changes)
    }

    fn err(&mut self, text: &str) {
        self.stream("stderr", text);
    }

    fn warn(&mut self, message: &str) {
        self.log("warning", message);
    }

    fn error(&mut self, message: &str) {
        self.log("error", message);
    }

    fn files(&self) -> Arc<dyn Files + Send + Sync> {
        Arc::new(sqlty_project::Disk)
    }

    fn write(&mut self, path: &Path, data: &[u8]) -> Result<(), String> {
        let parent = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        std::fs::write(path, data).map_err(|error| error.to_string())
    }

    fn run(&mut self, command: &[String]) -> Result<(bool, String), String> {
        let output = std::process::Command::new(&command[0])
            .args(&command[1..])
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|error| error.to_string())?;
        Ok((
            output.status.success(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }

    fn cwd(&self) -> PathBuf {
        std::env::current_dir().unwrap_or_default()
    }

    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn python(&self) -> Version {
        self.python
    }

    fn exits(&self) -> bool {
        self.exits
    }

    fn extra_roots(&self) -> Vec<PathBuf> {
        self.extra_roots.clone()
    }

    fn use_environment(&mut self, path: &Path, chosen_by: &'static str) -> Result<(), String> {
        let absolute = sqlty_python::project::normalized(&self.cwd().join(path));
        let found = sqlty_cli::native::Environment::at(&absolute, chosen_by == "--python")
            .map_err(|why| format!("{chosen_by} {}: {why}", path.display()))?;
        self.python = found.version;
        self.extra_roots = found.path;
        self.interpreter = found.interpreter;
        self.chosen_by = chosen_by;
        Ok(())
    }

    fn environment(&self) -> (PathBuf, &'static str) {
        (self.interpreter.clone(), self.chosen_by)
    }

    fn distribution(&self) -> &'static str {
        "wheel"
    }

    fn is_terminal(&self) -> bool {
        Python::attach(|py| {
            py.import("sys")
                .and_then(|sys| sys.getattr("stdout")?.call_method0("isatty"))
                .and_then(|tty| tty.extract())
                .unwrap_or(false)
        })
    }

    fn version(&self) -> String {
        Python::attach(|py| {
            py.import("sqlty")
                .and_then(|sqlty| sqlty.getattr("__version__"))
                .and_then(|version| version.extract())
                .unwrap_or_default()
        })
    }
}
