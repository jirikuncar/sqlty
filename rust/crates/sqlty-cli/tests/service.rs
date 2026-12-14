//! `sqlty service` as `sqlty-vet` asks it: a project on disk, one request per line.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sqlty_cli::service::{guarded, serve};

struct Project(String);

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("sqlty-service-{name}-{}", std::process::id()));
    assert!(std::fs::create_dir_all(&root).is_ok());
    for (path, text) in files {
        let path = root.join(path);
        assert!(std::fs::create_dir_all(path.parent().unwrap_or(&root)).is_ok());
        assert!(std::fs::write(path, text).is_ok());
    }
    root
}

fn open_project(name: &str, files: &[(&str, &str)]) -> (PathBuf, Project) {
    let root = project(name, files);
    let project = Project(root.display().to_string());
    (root, project)
}

fn ask(request: &Value) -> Value {
    answers(format!("{request}\n")).pop().unwrap_or_default()
}

fn answers(input: impl AsRef<[u8]>) -> Vec<Value> {
    let mut output = Vec::new();
    assert!(serve(&mut input.as_ref(), &mut output).is_ok());
    let text = String::from_utf8_lossy(&output);
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap_or_default())
        .collect()
}

fn query(project: &Project, path: &str, sql: &str) -> Value {
    ask(&json!({"op": "query", "root": project.0, "path": path, "sql": sql}))
}

fn declared(project: &Project, path: &str, sql: &str, declared: &Value) -> Value {
    request(project, path, &json!({"op": "query", "sql": sql}), declared)
}

fn request(project: &Project, path: &str, fields: &Value, extra: &Value) -> Value {
    let mut fields = fields.as_object().cloned().unwrap_or_default();
    fields.extend(extra.as_object().cloned().unwrap_or_default());
    fields.extend([
        ("root".to_string(), json!(project.0)),
        ("path".to_string(), json!(path)),
    ]);
    ask(&Value::Object(fields))
}

fn severities(project: &Project, path: &str) -> Value {
    ask(&json!({"op": "severities", "root": project.0, "path": path}))
}

fn suppress(project: &Project, path: &str, ignored: &Value) -> Value {
    request(project, path, &json!({"op": "suppress"}), ignored)
}

fn path(root: &Path, file: &str) -> String {
    root.join(file).display().to_string()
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
    let answer = severities(&project, &file);
    assert_eq!(answer["severities"]["unknown-column"], "warn");
    assert_eq!(answer["severities"]["redundant-optional"], "ignore");
    assert_eq!(
        answer["functions"],
        json!([{"import_path": "example.com/app/db.Store.Run", "query_param": "query"}])
    );
    assert_eq!(
        query(&project, &file, "SELECT id, name FROM users WHERE id = $1"),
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
    let answer = query(&project, &file, "SELECT nme FROM users");
    assert_eq!(answer["diagnostics"][0]["rule"], "unknown-column");
    assert_eq!(answer["diagnostics"][0]["severity"], "warn");
}

#[test]
fn a_schema_that_does_not_exist_is_a_warning_once_per_root() {
    for op in ["query", "severities"] {
        let (root, project) = open_project(op, &[("sqlty.toml", "schema = \"missing.sql\"\n")]);
        let file = path(&root, "q.go");
        let first = json!({"op": op, "root": project.0, "path": file, "sql": "SELECT 1"});
        let again = json!({"op": "query", "root": project.0, "path": file, "sql": "SELECT 1"});
        let found = answers(format!("{first}\n{again}\n"));
        let warning = found[0]["warnings"][0].as_str().unwrap_or_default();
        assert!(warning.contains("missing.sql"), "{warning}");
        assert_eq!(found[1]["warnings"], json!([]));
    }
}

#[test]
fn a_bad_request_is_an_error_and_the_service_keeps_serving() {
    let (root, project) = open_project("bad", &[]);
    let good = json!({"op": "severities", "root": project.0, "path": path(&root, "q.go")});
    let found = answers(
        [
            b"{\n{\"op\": \"nope\"}\n\xff\xfe\n",
            format!("{good}\n").as_bytes(),
        ]
        .concat(),
    );
    assert!(found[0]["error"].is_string());
    assert!(found[1]["error"]
        .as_str()
        .unwrap_or_default()
        .contains("nope"));
    assert!(found[2]["error"].is_string());
    assert!(found[3]["severities"].is_object());
}

#[test]
fn a_project_that_does_not_open_answers_its_error() {
    let project = Project("\0".into());
    for answer in [
        query(&project, "q.go", "SELECT 1"),
        severities(&project, "q.go"),
        suppress(&project, "q.go", &json!({})),
    ] {
        assert!(answer["error"].is_string(), "{answer}");
    }
}

#[test]
fn a_panic_is_an_error_with_a_bug_report_link_and_a_return_is_not() {
    assert_eq!(guarded(|| Ok(json!(7))), Ok(json!(7)));
    assert_eq!(guarded(|| Err("plain".into())), Err("plain".to_string()));
    let found = guarded(|| std::panic::panic_any("boom".to_string()))
        .err()
        .unwrap_or_default();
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
        &project,
        &file,
        "SELECT id, token, m FROM users WHERE token = $1 AND $2",
    );
    let go = |kind: &str| -> Vec<Value> {
        let found = answer[kind].as_array().cloned().unwrap_or_default();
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
    assert!(query(&bad.1, &path(&bad.0, "q.go"), "SELECT 1")["error"]
        .as_str()
        .unwrap_or_default()
        .contains("`NOT A TYPE` is not a SQL type"));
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
        query(&project, &file, "SELECT id FROM users")["dialect"],
        "mysql"
    );
    let routed = query(
        &project,
        &file,
        "-- sqlty: db=cache\nSELECT key FROM entries",
    );
    assert_eq!(routed["dialect"], "sqlite");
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
    let messages = |sql: &str| -> Vec<Value> {
        let answer = query(&project, &file, sql);
        (answer["diagnostics"].as_array().into_iter().flatten())
            .map(|found| found["message"].clone())
            .collect()
    };
    assert_eq!(
        messages("SELECT regexp_count('a', 'a') AS n"),
        ["function `regexp_count` needs PostgreSQL 15; this database allows >=14"]
    );
    assert!(messages("-- sqlty: db=new\nSELECT regexp_count('a', 'a') AS n").is_empty());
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
    let answer = query(&project, &path(&root, "q.go"), "SELECT p FROM t");
    assert_eq!(answer["diagnostics"], json!([]));
    assert_eq!(answer["columns"][0]["fields"][0]["name"], "city");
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
    let row = json!({"row": {"name": "int32", "value": {"name": "R", "type": "int32", "base": "int32", "names": ["int32", "int32"]}}});
    let answer = declared(&project, &file, "SELECT id FROM users", &row);
    assert_eq!(
        answer["judged"][0]["message"],
        "column `id` is BIGINT in PostgreSQL, but R is int32: use int64 or int in Go"
    );
    let bad = declared(&project, &file, "SELECT id FROM users", &json!({"row": 1}));
    assert!(bad["error"].is_string());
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
    let answer = suppress(&project, &file, &request);
    assert_eq!(answer["kept"], json!([]));
    assert_eq!(answer["unused"], json!([]));
    assert!(suppress(&project, &file, &json!({"found": 1}))["error"].is_string());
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
    let sql = "SELECT id FROM users WHERE id = @id";
    let typed = json!({"signature": {"name": "func(id int64)", "params": [{"name": "id", "type": "int64", "base": "int64"}]}});
    let call = json!({"signature": {"name": "func(id int64)", "params": [{"name": "id", "type": "int64", "base": "int64"}]}, "call": {"bound": {"by": "pgx", "of": "pgx.NamedArgs", "names": ["di"]}}});
    let first = declared(&project, &file, sql, &typed);
    assert_eq!(first["params"][0]["placeholder"], "@id");
    assert_eq!(declared(&project, &file, sql, &typed), first);
    assert_eq!(
        declared(&project, &file, sql, &call)["judged"][0]["message"],
        "`@id` has no value in pgx.NamedArgs (pgx binds NULL)"
    );
    assert_eq!(
        declared(&project, &other, sql, &typed)["params"][0]["sql_type"],
        "TEXT"
    );
}

#[test]
fn the_go_driver_definitions_are_answered_without_a_project() {
    let answer = ask(&json!({"op": "drivers"}));
    let names: Vec<&str> = (answer["drivers"].as_array().into_iter().flatten())
        .filter_map(|driver| driver["name"].as_str())
        .collect();
    assert!(names.contains(&"sqlx"));
    assert!(!names.contains(&"psycopg"));
}
