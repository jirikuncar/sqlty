use std::ffi::OsString;
use std::path::{Path, PathBuf};

use pyo3::prelude::*;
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
        let found = sqlty_cli::native::Environment::chosen(&self.cwd(), path, chosen_by)?;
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
