//! `sqlty_cli::run` on a host of its own: what a host that fails does to the command line.

#![expect(clippy::panic, reason = "the host fails on purpose")]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sqlty_cli::{run, Host, EXIT_ERROR};
use sqlty_python::project::Files;
use sqlty_python::types::stdlib::Version;

struct Crashing {
    err: String,
    crash: bool,
}

impl Host for Crashing {
    fn out(&mut self, _: &str) {}

    fn err(&mut self, text: &str) {
        self.err.push_str(text);
    }

    fn warn(&mut self, _: &str) {}

    fn error(&mut self, _: &str) {}

    fn files(&self) -> Arc<dyn Files + Send + Sync> {
        Arc::new(sqlty_project::Disk)
    }

    fn write(&mut self, _: &Path, _: &[u8]) -> Result<(), String> {
        Ok(())
    }

    fn run(&mut self, _: &[String]) -> Result<(bool, String), String> {
        Ok((true, String::new()))
    }

    fn cwd(&self) -> PathBuf {
        std::env::temp_dir()
    }

    fn env(&self, _: &str) -> Option<String> {
        None
    }

    fn python(&self) -> Version {
        (3, 14)
    }

    fn extra_roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    fn use_environment(&mut self, _: &Path, _: &'static str) -> Result<(), String> {
        Ok(())
    }

    fn environment(&self) -> (PathBuf, &'static str) {
        (PathBuf::new(), "")
    }

    fn distribution(&self) -> &'static str {
        "native"
    }

    fn is_terminal(&self) -> bool {
        false
    }

    fn version(&self) -> String {
        if self.crash {
            panic!("boom")
        }
        "1.2.3".to_owned()
    }
}

#[test]
fn a_panic_prints_a_bug_report_link_and_a_healthy_run_does_not() {
    let mut healthy = Crashing {
        err: String::new(),
        crash: false,
    };
    let code = run(["sqlty", "version"].map(OsString::from), &mut healthy);
    assert_eq!(code, 0);
    assert_eq!(healthy.err, "");
    let mut host = Crashing {
        err: String::new(),
        crash: true,
    };
    let code = run(["sqlty", "version"].map(OsString::from), &mut host);
    assert_eq!(code, EXIT_ERROR);
    assert_eq!(
        host.err,
        format!(
            "sqlty: crashed: boom\nThis is a bug in sqlty, please report it at {}\n",
            sqlty_python::report::issue_url("boom")
        )
    );
}
