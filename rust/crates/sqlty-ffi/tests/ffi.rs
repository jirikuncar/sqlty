//! The C ABI as the Go module calls it: a project on disk, one query of one file.

#![expect(clippy::expect_used, reason = "a bad answer fails the test")]

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sqlty_ffi::{
    guarded, sqlty_answer_bytes, sqlty_answer_free, sqlty_close, sqlty_drivers, sqlty_open,
    sqlty_query, sqlty_severities, sqlty_suppress, Answer, Project,
};

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("sqlty-ffi-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("creates the project");
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("creates it");
        std::fs::write(path, text).expect("writes the file");
    }
    root
}

fn open_project(name: &str, files: &[(&str, &str)]) -> (PathBuf, *mut Project) {
    let root = project(name, files);
    let project = open(root.to_str().expect("UTF-8").as_bytes());
    (root, project)
}

fn open(root: &[u8]) -> *mut Project {
    unsafe { sqlty_open(root.as_ptr(), root.len()) }
}

fn query(project: *mut Project, path: &[u8], sql: &[u8]) -> Value {
    declared(project, path, sql, b"")
}

fn declared(project: *mut Project, path: &[u8], sql: &[u8], declared: &[u8]) -> Value {
    read(unsafe {
        sqlty_query(
            project,
            path.as_ptr(),
            path.len(),
            sql.as_ptr(),
            sql.len(),
            declared.as_ptr(),
            declared.len(),
        )
    })
}

fn severities(project: *mut Project, path: &[u8]) -> Value {
    read(unsafe { sqlty_severities(project, path.as_ptr(), path.len()) })
}

fn suppress(project: *mut Project, path: &[u8], request: &[u8]) -> Value {
    read(unsafe {
        sqlty_suppress(
            project,
            path.as_ptr(),
            path.len(),
            request.as_ptr(),
            request.len(),
        )
    })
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
    let (root, project) = open_project(
        "settings",
        &[
            (
                "sqlty.toml",
                "schema = \"schema.sql\"\n\n[[functions]]\nimport-path = \"example.com/app/db.Store.Run\"\nquery-param = \"query\"\n\n[databases.other]\nschema = \"schema.sql\"\n\n[[databases.other.functions]]\nimport-path = \"example.com/app/db.Other\"\nquery-param = \"query\"\n\n[rules]\nunknown-column = \"warn\"\n",
            ),
            (
                "schema.sql",
                "CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT);",
            ),
        ],
    );
    let file = path(&root, "users.go");
    let answer = severities(project, &file);
    assert_eq!(answer["severities"]["unknown-column"], "warn");
    assert_eq!(answer["severities"]["redundant-optional"], "ignore");
    assert_eq!(
        answer["functions"],
        json!([{"import_path": "example.com/app/db.Store.Run", "query_param": "query"}])
    );
    assert_eq!(
        query(project, &file, b"SELECT id, name FROM users WHERE id = $1"),
        json!({
            "returns_rows": true,
            "columns": [
                {"name": "id", "sql_type": "BIGINT", "nullable": false, "json": null, "configured": null, "types": ["int64", "int"], "type": "int64"},
                {"name": "name", "sql_type": "TEXT", "nullable": true, "json": null, "configured": null, "types": ["string", "[]byte"], "type": "*string"},
            ],
            "params": [{"index": 1, "name": null, "sql_type": "BIGINT", "nullable": null, "configured": null, "types": ["int64", "int"], "placeholder": "$1"}],
            "diagnostics": [],
            "dialect": "postgres",
            "database": "PostgreSQL",
            "warnings": [],
        })
    );
    let answer = query(project, &file, b"SELECT nme FROM users");
    assert_eq!(answer["diagnostics"][0]["rule"], "unknown-column");
    assert_eq!(answer["diagnostics"][0]["severity"], "warn");
    unsafe { sqlty_close(project) };
}

type Ask = fn(*mut Project, &[u8]) -> Value;

#[test]
fn a_schema_that_does_not_exist_is_a_warning_once() {
    let entries: [(&str, Ask); 2] = [
        ("query", |project, file| query(project, file, b"SELECT 1")),
        ("severities", severities),
    ];
    for (name, first_ask) in entries {
        let (root, project) = open_project(name, &[("sqlty.toml", "schema = \"missing.sql\"\n")]);
        let file = path(&root, "q.go");
        let first = first_ask(project, &file);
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
}

#[test]
fn text_that_is_not_utf8_is_an_error() {
    let (_, project) = open_project("utf8", &[]);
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
    for answer in [
        query(project, b"", b""),
        severities(project, b""),
        suppress(project, b"", b"{}"),
    ] {
        assert!(answer["error"]
            .as_str()
            .expect("an error")
            .contains("invalid utf-8"));
    }
    unsafe { sqlty_close(project) };
}

#[test]
fn a_panic_is_an_error_with_a_bug_report_link_and_a_return_is_not() {
    assert_eq!(guarded(|| Ok(7)), Ok(7));
    assert_eq!(
        guarded::<()>(|| Err("plain".into())),
        Err("plain".to_string())
    );
    let found: Result<(), String> = guarded(|| std::panic::panic_any("boom".to_string()));
    let found = found.expect_err("a panic");
    assert!(
        found.starts_with("sqlty crashed: boom; please report it at https://"),
        "{found}"
    );
}

#[test]
fn a_column_or_parameter_has_the_configured_type_its_types_entry_names() {
    let (root, project) = open_project(
        "types",
        &[
            (
                "sqlty.toml",
                "schema = \"schema.sql\"\n\n[types]\nuuid = \"github.com/google/uuid.UUID\"\n\
                 BOOLEAN = \"int\"\n\"users.id\" = \"example.com/app.UserID\"\n\"users.n\" = \"int\"\n\n\
                 [deprecated-columns]\n\"users.token\" = {}\n",
            ),
            (
                "schema.sql",
                "CREATE TABLE users (id BIGINT PRIMARY KEY, token UUID NOT NULL, n INT NOT NULL, m INT);",
            ),
        ],
    );
    let file = path(&root, "users.go");
    let answer = query(
        project,
        &file,
        b"SELECT id, token, m FROM users WHERE token = $1 AND $2",
    );
    let go = |kind: &str| -> Vec<Value> {
        let found = answer[kind].as_array().expect("a list");
        found
            .iter()
            .map(|item| item["configured"].clone())
            .collect()
    };
    assert_eq!(
        go("columns"),
        [
            json!("example.com/app.UserID"),
            json!("github.com/google/uuid.UUID"),
            Value::Null
        ]
    );
    assert_eq!(
        go("params"),
        [json!("github.com/google/uuid.UUID"), json!("int")]
    );
    let bad = open_project(
        "bad-types",
        &[("sqlty.toml", "[types]\n\"NOT A TYPE\" = \"int\"\n")],
    );
    assert!(query(bad.1, &path(&bad.0, "q.go"), b"SELECT 1")["error"]
        .as_str()
        .expect("an error")
        .contains("`NOT A TYPE` is not a SQL type"));
    unsafe { sqlty_close(project) };
    unsafe { sqlty_close(bad.1) };
}

#[test]
fn a_query_answers_the_dialect_it_is_read_in() {
    let (root, project) = open_project(
        "dialect",
        &[
            (
                "sqlty.toml",
                "dialect = \"MySQL\"\nschema = \"app.sql\"\n\n\
                 [databases.cache]\ndialect = \"sqlite\"\nschema = \"cache.sql\"\n",
            ),
            ("app.sql", "CREATE TABLE users (id BIGINT PRIMARY KEY);"),
            ("cache.sql", "CREATE TABLE entries (key TEXT PRIMARY KEY);"),
        ],
    );
    let file = path(&root, "users.go");
    assert_eq!(
        query(project, &file, b"SELECT id FROM users")["dialect"],
        "mysql"
    );
    let routed = query(
        project,
        &file,
        b"-- sqlty: db=cache\nSELECT key FROM entries",
    );
    assert_eq!(routed["dialect"], "sqlite");
    unsafe { sqlty_close(project) };
}

#[test]
fn a_query_reports_what_the_oldest_server_of_its_database_lacks() {
    let (root, project) = open_project(
        "versions",
        &[(
            "sqlty.toml",
            "version = \">=14\"\n\n[databases.new]\nversion = \">=17\"\n",
        )],
    );
    let file = path(&root, "users.go");
    let messages = |sql: &[u8]| -> Vec<Value> {
        let answer = query(project, &file, sql);
        (answer["diagnostics"].as_array().into_iter().flatten())
            .map(|found| found["message"].clone())
            .collect()
    };
    assert_eq!(
        messages(b"SELECT regexp_count('a', 'a') AS n"),
        ["function `regexp_count` needs PostgreSQL 15; this database allows >=14"]
    );
    assert!(messages(b"-- sqlty: db=new\nSELECT regexp_count('a', 'a') AS n").is_empty());
    unsafe { sqlty_close(project) };
}

#[test]
fn a_composite_column_lists_its_fields() {
    let (root, project) = open_project(
        "go-types",
        &[
            ("sqlty.toml", "schema = \"app.sql\"\n"),
            (
                "app.sql",
                "CREATE TYPE address AS (city TEXT); CREATE TABLE t (p address);",
            ),
        ],
    );
    let answer = query(project, &path(&root, "q.go"), b"SELECT p FROM t");
    assert_eq!(answer["diagnostics"], json!([]));
    assert_eq!(answer["columns"][0]["fields"][0]["name"], "city");
    unsafe { sqlty_close(project) };
}

#[test]
fn a_declared_row_type_is_judged_and_a_bad_declaration_is_an_error() {
    let (root, project) = open_project(
        "declared",
        &[
            ("sqlty.toml", "schema = \"schema.sql\"\n"),
            ("schema.sql", "CREATE TABLE users (id BIGINT PRIMARY KEY);"),
        ],
    );
    let file = path(&root, "q.go");
    let row = br#"{"row": {"name": "int32", "value": {"name": "R", "type": "int32", "base": "int32", "names": ["int32", "int32"]}}}"#;
    let answer = declared(project, &file, b"SELECT id FROM users", row);
    assert_eq!(
        answer["judged"][0]["message"],
        "column `id` is BIGINT in PostgreSQL, but R is int32: use int64 or int in Go"
    );
    let bad = declared(project, &file, b"SELECT id FROM users", b"{");
    assert!(bad["error"].is_string());
    unsafe { sqlty_close(project) };
}

#[test]
fn go_comments_suppress_with_the_settings_of_their_file() {
    let (root, project) = open_project(
        "suppress",
        &[("sqlty.toml", "[rules]\nunused-ignore = \"ignore\"\n")],
    );
    let file = path(&root, "q.go");
    let request = json!({
        "comments": [[1, "// sqlty: ignore[unknown-table]"], [2, "// sqlty: ignore"]],
        "found": [[1, "unknown-table"]],
    });
    let answer = suppress(project, &file, request.to_string().as_bytes());
    assert_eq!(answer["kept"], json!([]));
    assert_eq!(answer["unused"], json!([]));
    for bad in [&b"[]"[..], b"{\"found\": 1}", &[0xff]] {
        assert!(suppress(project, &file, bad)["error"].is_string());
    }
    unsafe { sqlty_close(project) };
}

#[test]
fn a_query_read_with_pgx_names_is_answered_again_under_the_same_settings_only() {
    let (root, project) = open_project(
        "pgx",
        &[
            ("sqlty.toml", "schema = \"schema.sql\"\n"),
            ("schema.sql", "CREATE TABLE users (id BIGINT PRIMARY KEY);"),
            ("other/sqlty.toml", "schema = \"schema.sql\"\n"),
            (
                "other/schema.sql",
                "CREATE TABLE users (id TEXT PRIMARY KEY);",
            ),
        ],
    );
    let (file, other) = (path(&root, "q.go"), path(&root, "other/q.go"));
    let sql = b"SELECT id FROM users WHERE id = @id";
    let typed = br#"{"signature": {"name": "func(id int64)", "params": [{"name": "id", "type": "int64", "base": "int64"}]}}"#;
    let call = br#"{"signature": {"name": "func(id int64)", "params": [{"name": "id", "type": "int64", "base": "int64"}]}, "call": {"bound": {"by": "pgx", "of": "pgx.NamedArgs", "names": ["di"]}}}"#;
    let first = declared(project, &file, sql, typed);
    assert_eq!(first["params"][0]["placeholder"], "@id");
    assert_eq!(declared(project, &file, sql, typed), first);
    assert_eq!(
        declared(project, &file, sql, call)["judged"][0]["message"],
        "`@id` has no value in pgx.NamedArgs (pgx binds NULL)"
    );
    assert_eq!(
        declared(project, &other, sql, typed)["params"][0]["sql_type"],
        "TEXT"
    );
    unsafe { sqlty_close(project) };
}

#[test]
fn the_go_driver_definitions_are_answered_without_a_project() {
    let answer = read(sqlty_drivers());
    let names: Vec<&str> = answer["drivers"]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|driver| driver["name"].as_str())
        .collect();
    assert!(names.contains(&"sqlx"));
    assert!(!names.contains(&"psycopg"));
}
