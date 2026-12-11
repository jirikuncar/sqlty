//! `check --watch` on a host whose file watcher is a script: after each change, the output
//! is what a fresh `sqlty check` prints.

#![expect(clippy::expect_used, reason = "a failed setup fails the test")]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sqlty_cli::{run, Changes, FileChanges, Host, EXIT_INTERRUPTED};
use sqlty_python::project::Files;
use sqlty_python::types::stdlib::Version;

type Step = (&'static str, Option<&'static str>);

const TOUCHED: &str = "<touched>";

struct Scripted {
    root: PathBuf,
    out: String,
    steps: Vec<Vec<Step>>,
}

impl Host for Scripted {
    fn out(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn err(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn warn(&mut self, message: &str) {
        self.out.push_str(&format!("{message}\n"));
    }

    fn error(&mut self, message: &str) {
        self.out.push_str(&format!("{message}\n"));
    }

    fn files(&self) -> Arc<dyn Files + Send + Sync> {
        Arc::new(sqlty_project::Disk)
    }

    fn write(&mut self, path: &Path, data: &[u8]) -> Result<(), String> {
        fs::write(path, data).map_err(|error| error.to_string())
    }

    fn run(&mut self, _: &[String]) -> Result<(bool, String), String> {
        Ok((true, String::new()))
    }

    fn cwd(&self) -> PathBuf {
        self.root.clone()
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
        true
    }

    fn version(&self) -> String {
        String::new()
    }

    fn flush(&mut self) {
        self.out.push_str("<run>\n");
    }

    fn watch(&mut self, _: &[PathBuf]) -> Result<Changes, String> {
        let root = self.root.clone();
        let steps = std::mem::take(&mut self.steps);
        Ok(Box::new(steps.into_iter().map(move |step| {
            step.iter()
                .map(|&(path, text)| {
                    if text != Some(TOUCHED) {
                        apply(&root, path, text);
                    }
                    root.join(path)
                })
                .collect()
        })))
    }
}

fn apply(root: &Path, path: &str, text: Option<&str>) {
    let path = root.join(path);
    match text {
        Some(text) => {
            fs::create_dir_all(path.parent().expect("a parent")).expect("creates");
            fs::write(&path, text).expect("writes");
        }
        None => fs::remove_file(&path).expect("removes"),
    }
}

fn host(name: &str, steps: Vec<Vec<Step>>) -> Scripted {
    let root = std::env::temp_dir().join(format!("sqlty-watch-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in FILES {
        apply(&root, path, Some(text));
    }
    Scripted {
        root,
        out: String::new(),
        steps,
    }
}

const FILES: [(&str, &str); 3] = [
    ("pyproject.toml", "[tool.sqlty]\nschema = \"schema.sql\"\n"),
    (
        "schema.sql",
        "CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL);",
    ),
    (
        "app/a.py",
        "from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT id FROM users\")\n",
    ),
];

const UNKNOWN: &str =
    "from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT idd FROM users\")\n";

fn session() -> Vec<Vec<Step>> {
    vec![
        vec![("app/a.py", Some(UNKNOWN))],
        vec![(
            "schema.sql",
            Some("CREATE TABLE users (idd INT PRIMARY KEY, name TEXT NOT NULL);"),
        )],
        vec![("app/b.py", Some(UNKNOWN.replace("idd", "id").leak()))],
        vec![
            ("app/b.py", None),
            ("app/c.py", Some(UNKNOWN.replace("idd", "id").leak())),
        ],
        vec![(
            "pyproject.toml",
            Some("[tool.sqlty]\nschema = \"schema.sql\"\nextend-exclude = [\"app/c.py\"]\n"),
        )],
        vec![("app/ignored.txt", Some("x"))],
        vec![(
            "pyproject.toml",
            Some("[tool.sqlty]\nschema = \"db/schema.ddl\"\nextend-exclude = [\"app/c.*\"]\n"),
        )],
        vec![("app/c.sql", Some("SELECT 1"))],
        vec![(
            "db/schema.ddl",
            Some("CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL);"),
        )],
    ]
}

fn check(host: &mut Scripted, args: &[&str]) -> i32 {
    let args = ["sqlty", "check", ".", "--color", "never"]
        .iter()
        .chain(args);
    run(args.map(OsString::from), host)
}

#[test]
fn each_change_prints_what_a_fresh_check_prints() {
    let mut watched = host("session", session());
    assert_eq!(check(&mut watched, &["--watch"]), EXIT_INTERRUPTED);
    let runs: Vec<&str> = watched.out.split("<run>\n").collect();

    let mut fresh = host("session", Vec::new());
    let mut expected = Vec::new();
    check(&mut fresh, &[]);
    expected.push(std::mem::take(&mut fresh.out));
    for step in session() {
        for (path, text) in &step {
            apply(&fresh.root, path, *text);
        }
        if step
            .iter()
            .all(|(path, _)| path.ends_with(".txt") || path.ends_with("c.sql"))
        {
            expected.push(String::new());
            continue;
        }
        check(&mut fresh, &[]);
        expected.push(format!("\x1b[2J\x1b[H{}", std::mem::take(&mut fresh.out)));
    }
    expected.push(String::new());
    for (index, (run, fresh)) in runs.iter().zip(&expected).enumerate() {
        assert_eq!(run, fresh, "run {index}");
    }
    assert_eq!(runs.len(), expected.len());
}

#[test]
fn an_error_is_reported_and_the_watch_goes_on() {
    let broken = "[tool.sqlty]\nschema = \"schema.sql\"\nuntyped = \"skp\"\n";
    let mut watched = host(
        "broken",
        vec![
            vec![("pyproject.toml", Some(broken))],
            vec![("pyproject.toml", Some(FILES[0].1))],
            vec![("app/a.py", Some(UNKNOWN))],
        ],
    );
    assert_eq!(check(&mut watched, &["--watch"]), EXIT_INTERRUPTED);
    let runs: Vec<&str> = watched.out.split("<run>\n").collect();
    assert!(runs[1].contains("sqlty: error:"), "{}", runs[1]);
    assert!(runs[3].contains("[unknown-column]"), "{}", runs[3]);
}

#[test]
fn fix_watch_fixes_each_change_and_settles_after_its_own_write() {
    let mut watched = host(
        "fix",
        vec![
            vec![("app/a.py", Some(UNKNOWN))],
            vec![("app/a.py", Some(TOUCHED))],
        ],
    );
    let writes = watched.root.join("app/a.py");
    assert_eq!(check(&mut watched, &["--watch", "--fix"]), EXIT_INTERRUPTED);
    let runs: Vec<&str> = watched.out.split("<run>\n").collect();
    assert!(runs[1].contains("Fixed 1"), "{}", runs[1]);
    assert_eq!(runs[2], "");
    assert_eq!(fs::read_to_string(writes).expect("reads"), FILES[2].1);
}

#[test]
fn watch_conflicts_with_show_files() {
    let mut host = host("conflict", Vec::new());
    assert_eq!(check(&mut host, &["--watch", "--show-files"]), 2);
    assert!(host.out.contains("cannot be used with"), "{}", host.out);
}

#[test]
fn json_output_prints_one_document_per_check_without_clearing() {
    let mut watched = host("json", vec![vec![("app/a.py", Some(UNKNOWN))]]);
    let code = check(&mut watched, &["--watch", "--output-format", "json"]);
    assert_eq!(code, EXIT_INTERRUPTED);
    let runs: Vec<&str> = watched.out.split("<run>\n").collect();
    assert_eq!(runs[0], "[]\n");
    assert!(runs[1].starts_with("[\n  {"), "{}", runs[1]);
    assert!(!watched.out.contains('\x1b'));
}

#[test]
fn the_file_watcher_reports_writes_close_together_and_stops_when_interrupted() {
    let root = host("native", Vec::new()).root;
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    let interrupted = move || stopped.load(std::sync::atomic::Ordering::Relaxed);
    let missing = root.join("missing");
    let mut changes =
        FileChanges::new(&[root.clone(), missing], Box::new(interrupted)).expect("watches");
    let written = [root.join("app/a.py"), root.join("app/b.py")];
    for path in &written {
        fs::write(path, UNKNOWN).expect("writes");
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    let batch = changes.next().expect("a batch");
    assert_eq!(batch, written, "one batch holds the writes close together");
    let later = written[0].clone();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        fs::write(&later, UNKNOWN).expect("writes");
    });
    let batch = changes.next().expect("a batch");
    writer.join().expect("joins");
    assert_eq!(batch, written[..1], "a write after a quiet spell");
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(changes.next(), None);
}
