//! `sqlty_cli::run` on a host of its own: what a host that fails, or keeps the defaults of
//! [`Host`], does to the command line.

#![expect(clippy::expect_used, reason = "a failed setup fails the test")]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use sqlty_cli::{run, Changes, Host, EXIT_ERROR, EXIT_INTERRUPTED};
use sqlty_python::project::{Files, Listing, Read};
use sqlty_python::types::stdlib::Version;

struct Vanishing {
    gone: Arc<AtomicBool>,
}

impl Files for Vanishing {
    fn read(&self, path: &Path) -> Read {
        match self.gone.load(Ordering::Relaxed) {
            true => Read::Missing,
            false => sqlty_project::Disk.read(path),
        }
    }

    fn list(&self, path: &Path) -> Listing {
        sqlty_project::Disk.list(path)
    }
}

struct Crashing {
    err: String,
    crash: bool,
    cwd: PathBuf,
    gone: Arc<AtomicBool>,
    written: Vec<(PathBuf, Vec<u8>)>,
}

fn crashing(crash: bool, cwd: PathBuf) -> Crashing {
    Crashing {
        err: String::new(),
        crash,
        cwd,
        gone: Arc::new(AtomicBool::new(false)),
        written: Vec::new(),
    }
}

impl Host for Crashing {
    fn out(&mut self, _: &str) {}

    fn err(&mut self, text: &str) {
        self.err.push_str(text);
    }

    fn warn(&mut self, _: &str) {}

    fn error(&mut self, _: &str) {}

    fn files(&self) -> Arc<dyn Files + Send + Sync> {
        Arc::new(Vanishing {
            gone: Arc::clone(&self.gone),
        })
    }

    fn write(&mut self, path: &Path, data: &[u8]) -> Result<(), String> {
        self.gone.store(true, Ordering::Relaxed);
        self.written.push((path.to_path_buf(), data.to_vec()));
        Ok(())
    }

    fn run(&mut self, _: &[String]) -> Result<(bool, String), String> {
        Ok((true, String::new()))
    }

    fn cwd(&self) -> PathBuf {
        self.cwd.clone()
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
        assert!(!self.crash, "boom");
        "1.2.3".to_owned()
    }

    fn watch(&mut self, _: &[PathBuf]) -> Result<Changes, String> {
        Ok(Box::new(std::iter::empty()))
    }
}

#[test]
fn a_panic_prints_a_bug_report_link_and_a_healthy_run_does_not() {
    let mut healthy = crashing(false, std::env::temp_dir());
    let code = run(["sqlty", "version"].map(OsString::from), &mut healthy);
    assert_eq!(code, 0);
    assert_eq!(healthy.err, "");
    let mut host = crashing(true, std::env::temp_dir());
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

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("sqlty-host-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("creates");
        std::fs::write(path, text).expect("writes");
    }
    root
}

#[test]
fn a_host_that_cannot_find_an_environment_or_flush_still_watches() {
    let root = project("watch", &[("app/a.py", "a = 1\n")]);
    let mut host = crashing(false, root.clone());
    let args = ["sqlty", "check", "--watch", "--project", "app"];
    assert_eq!(run(args.map(OsString::from), &mut host), EXIT_INTERRUPTED);
    assert_eq!(host.err, "");
    std::fs::remove_dir_all(&root).expect("removes");
}

#[test]
fn a_file_gone_before_its_rewrite_is_written_anew() {
    let query = "q = \"--sql\\nSELECT 1 AS n\"\r\n";
    let root = project("vanishing", &[("a.py", query), ("b.py", query)]);
    let mut host = crashing(false, root.clone());
    let args = ["sqlty", "rewrite", "a.py", "b.py"];
    assert_eq!(run(args.map(OsString::from), &mut host), 0);
    let written: Vec<(&Path, String)> = host
        .written
        .iter()
        .map(|(path, data)| {
            (
                path.strip_prefix(&root).expect("inside"),
                String::from_utf8_lossy(data).into_owned(),
            )
        })
        .collect();
    let rewritten = "from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT 1 AS n\")\n";
    assert_eq!(
        written,
        [
            (Path::new("a.py"), rewritten.replace('\n', "\r\n")),
            (Path::new("b.py"), rewritten.to_string()),
        ]
    );
    std::fs::remove_dir_all(&root).expect("removes");
}
