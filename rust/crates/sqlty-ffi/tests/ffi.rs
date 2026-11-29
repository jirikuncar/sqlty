//! The C ABI as the Go module calls it: a project on disk, one query of one file.

#![expect(clippy::expect_used, reason = "a bad answer fails the test")]

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sqlty_ffi::{
    guarded, sqlty_answer_bytes, sqlty_answer_free, sqlty_close, sqlty_open, sqlty_query,
    sqlty_severities, Answer, Project,
};

/// A project directory with `files`, named after the test.
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("sqlty-ffi-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("creates the project");
    for (path, text) in files {
        std::fs::write(root.join(path), text).expect("writes the file");
    }
    root
}

fn open(root: &[u8]) -> *mut Project {
    unsafe { sqlty_open(root.as_ptr(), root.len()) }
}

fn query(project: *mut Project, path: &[u8], sql: &[u8]) -> Value {
    read(unsafe { sqlty_query(project, path.as_ptr(), path.len(), sql.as_ptr(), sql.len()) })
}

fn severities(project: *mut Project, path: &[u8]) -> Value {
    read(unsafe { sqlty_severities(project, path.as_ptr(), path.len()) })
}

fn read(answer: *mut Answer) -> Value {
    unsafe {
        let mut len = 0;
        let bytes = std::slice::from_raw_parts(sqlty_answer_bytes(answer, &mut len), len);
        let value = serde_json::from_slice(bytes).expect("JSON");
        sqlty_answer_free(answer);
        value
    }
}

fn path(root: &Path, file: &str) -> Vec<u8> {
    root.join(file).to_str().expect("UTF-8").as_bytes().to_vec()
}

#[test]
fn a_query_is_read_with_the_settings_of_its_file() {
    let root = project(
        "settings",
        &[
            (
                "sqlty.toml",
                "schema = \"schema.sql\"\n\n[rules]\nunknown-column = \"warn\"\n",
            ),
            (
                "schema.sql",
                "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT);",
            ),
        ],
    );
    let project = open(root.to_str().expect("UTF-8").as_bytes());
    let file = path(&root, "users.go");
    let answer = severities(project, &file);
    assert_eq!(answer["severities"]["unknown-column"], "warn");
    assert_eq!(answer["severities"]["redundant-optional"], "ignore");
    assert_eq!(
        query(project, &file, b"SELECT id, name FROM users WHERE id = $1"),
        json!({
            "returns_rows": true,
            "columns": [
                {"name": "id", "sql_type": "BIGINT", "python_type": "int", "nullable": false},
                {"name": "name", "sql_type": "TEXT", "python_type": "str", "nullable": true},
            ],
            "params": [{"index": 1, "name": null, "sql_type": "BIGINT", "nullable": null}],
            "diagnostics": [],
            "warnings": [],
        })
    );
    let answer = query(project, &file, b"SELECT nme FROM users");
    assert_eq!(answer["diagnostics"][0]["rule"], "unknown-column");
    assert_eq!(answer["diagnostics"][0]["severity"], "warn");
    unsafe { sqlty_close(project) };
}

#[test]
fn a_schema_that_does_not_exist_is_a_warning_once() {
    let root = project("missing", &[("sqlty.toml", "schema = \"missing.sql\"\n")]);
    let project = open(root.to_str().expect("UTF-8").as_bytes());
    let file = path(&root, "q.go");
    let first = query(project, &file, b"SELECT 1");
    assert!(
        first["warnings"][0]
            .as_str()
            .expect("a warning")
            .contains("missing.sql"),
        "{first}"
    );
    assert_eq!(query(project, &file, b"SELECT 1")["warnings"], json!([]));
    unsafe { sqlty_close(project) };
}

#[test]
fn severities_answer_the_warnings_before_any_query() {
    let root = project(
        "missing-severities",
        &[("sqlty.toml", "schema = \"absent.sql\"\n")],
    );
    let project = open(root.to_str().expect("UTF-8").as_bytes());
    let file = path(&root, "q.go");
    let first = severities(project, &file);
    assert!(
        first["warnings"][0]
            .as_str()
            .expect("a warning")
            .contains("absent.sql"),
        "{first}"
    );
    assert_eq!(query(project, &file, b"SELECT 1")["warnings"], json!([]));
    unsafe { sqlty_close(project) };
}

#[test]
fn text_that_is_not_utf8_is_an_error() {
    let root = project("utf8", &[]);
    let project = open(root.to_str().expect("UTF-8").as_bytes());
    let answer = query(project, &[0xff], b"SELECT 1");
    assert!(answer["error"]
        .as_str()
        .expect("an error")
        .contains("invalid utf-8"));
    unsafe { sqlty_close(project) };
}

#[test]
fn a_project_that_does_not_open_answers_its_error() {
    let project = open(&[0xff]);
    for answer in [query(project, b"", b""), severities(project, b"")] {
        assert!(answer["error"]
            .as_str()
            .expect("an error")
            .contains("invalid utf-8"));
    }
    unsafe { sqlty_close(project) };
}

#[test]
fn a_panic_is_an_error_with_a_bug_report_link() {
    let found: Result<(), String> = guarded(|| std::panic::panic_any("boom".to_string()));
    let found = found.expect_err("a panic");
    assert!(
        found.starts_with("sqlty crashed: boom; please report it at https://"),
        "{found}"
    );
}
