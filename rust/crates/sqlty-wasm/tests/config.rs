//! The configuration a request carries: its dialect, `sqlty.toml` settings, the settings a host
//! resolved, and the sqlty table of a file.

#![expect(clippy::unwrap_used, reason = "a malformed answer fails the test")]

use serde_json::{json, Value};
use sqlty_wasm::run;

const SCHEMA: &str = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);";

fn ask(request: &Value) -> Value {
    serde_json::from_str(&run(&request.to_string())).unwrap()
}

#[test]
fn the_dialect_is_postgres_by_default() {
    let answer = ask(&json!({"op": "analyze", "source": "q = \"--sql\\nSELECT 1::text AS n\""}));
    assert_eq!(answer["queries"][0]["row_type"], "tuple[str]");
}

#[test]
fn an_unknown_dialect_is_an_error() {
    let answer = ask(&json!({"op": "analyze", "source": "", "dialect": "postgress"}));
    assert!(answer["error"].as_str().unwrap().contains("postgress"));
}

#[test]
fn config_sets_the_dialect_import_style_and_rules() {
    let source = "q = \"--sql\\nSELECT * FROM users\"\n";
    let config = "dialect = \"sqlite\"\nimport-style = \"import sqlty\"\n\n[rules]\nstale-rewrite = \"error\"\n";
    let answer = ask(
        &json!({"op": "analyze", "source": source, "schema": SCHEMA, "dialect": "mysql", "config": config}),
    );
    assert_eq!(answer["diagnostics"][0]["rule"], "stale-rewrite");
    assert_eq!(answer["diagnostics"][0]["severity"], "error");
    assert_eq!(
        answer["rewritten"],
        "import sqlty\nq = sqlty.SQL[tuple[int, str, str | None]](\"--sql\\nSELECT * FROM users\")\n"
    );
    let source = "q = \"--sql\\nSELECT 1 = 1 AS b\"\n";
    for (dialect, row_type) in [("postgres", "tuple[bool]"), ("sqlite", "tuple[int]")] {
        let config = format!("dialect = \"{dialect}\"");
        let answer =
            ask(&json!({"op": "analyze", "source": source, "dialect": "mysql", "config": config}));
        assert_eq!(answer["queries"][0]["row_type"], row_type);
    }
}

#[test]
fn config_errors_are_reported_as_sqlty_check_reports_them() {
    for (config, message) in [
        (
            "dialet = \"mysql\"",
            "unknown key 'dialet' in [tool.sqlty] (did you mean 'dialect'?)",
        ),
        (
            "schema = \"schema.sql\"",
            "the WebAssembly engine reads only deprecated-columns, dialect, driver, import-style, max-query-variants, param-types, preview, rules, tenancy, types, version, not 'schema'",
        ),
        ("import-style = \"from x\"", "Unsupported import-style"),
        ("param-types = 1", "param-types must be true or false"),
    ] {
        let answer =
            ask(&json!({"op": "analyze", "source": "", "dialect": "postgres", "config": config}));
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn config_answers_the_sqlty_table_of_a_file() {
    let config = |path: &str, source: &str| {
        ask(&json!({"op": "config", "source": source, "path": path, "dialect": ""}))
    };
    let pyproject = "[project]\nname = \"app\"\n\n[tool.sqlty]\nschema = \"db/schema.sql\"\nextend = \"../base.toml\"\n";
    assert_eq!(
        config("/app/pyproject.toml", pyproject),
        json!({"config": {"schema": "db/schema.sql", "extend": "../base.toml"}})
    );
    assert_eq!(
        config("pyproject.toml", "[project]\nname = \"app\"\n"),
        Value::Null
    );
    let required = ask(&json!({
        "op": "config", "source": "", "path": "/base/pyproject.toml", "dialect": "", "required": true,
    }));
    assert_eq!(
        required["error"],
        "/base/pyproject.toml: no [tool.sqlty] table"
    );
    assert_eq!(
        config("/app/sqlty.toml", "dialet = \"sqlite\"")["error"],
        "/app/sqlty.toml: unknown key 'dialet' in [tool.sqlty] (did you mean 'dialect'?); expected one of: dialect, version, driver, python, python-version, schema, migrations, migration-tool, queries, query-format, rules, overrides, import-style, untyped, json-types, param-types, row-style, preview, max-query-variants, coerce-row-types, functions, types, deprecated-columns, tenancy, format-command, extend, databases, baseline, exclude, extend-exclude, respect-gitignore"
    );
}

#[test]
fn settings_resolved_by_the_host_apply_with_their_types() {
    let source = "q = \"--sql\\nSELECT d FROM t\"\n";
    let settings = json!({
        "dialect": "sqlite",
        "schema": "ignored by the engine.sql",
        "types": {"DATE": "datetime.date"},
        "deprecated-columns": {"t.d": {"use": "e"}},
        "tenancy": {"table": "t", "columns": ["t.d"]},
        "rules": {"stale-rewrite": {"severity": "error"}},
    });
    let answer = ask(&json!({
        "op": "analyze", "source": source, "schema": "CREATE TABLE t (d DATE NOT NULL);",
        "dialect": "postgres", "settings": settings,
    }));
    assert_eq!(answer["queries"][0]["row_type"], "tuple[datetime.date]");
    assert_eq!(answer["diagnostics"][0]["severity"], "error");
    let rules: Vec<&str> = answer["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|found| found["rule"].as_str())
        .collect();
    assert!(rules.contains(&"deprecated-column"), "{answer}");
    assert!(rules.contains(&"tenant-scope"), "{answer}");
    let bad = ask(&json!({
        "op": "analyze", "source": source, "dialect": "postgres",
        "settings": {"types": {"NOT A TYPE": "str"}},
    }));
    assert_eq!(
        bad["error"],
        "[tool.sqlty.types]: `NOT A TYPE` is not a SQL type"
    );
    let bad = ask(&json!({
        "op": "analyze", "source": source, "dialect": "postgres",
        "settings": {"rules": {"stale-rewrite": "loud"}},
    }));
    assert!(bad["error"].as_str().unwrap().contains("loud"), "{bad}");
}

#[test]
fn settings_of_a_file_take_its_database_and_overrides() {
    let source = "q = \"--sql\\nSELECT d FROM t\"\n";
    let config = "[rules]\nstale-rewrite = \"warn\"\n\n[databases.lite]\ndialect = \"sqlite\"\ninclude = [\"lite\"]\n\n[[overrides]]\ninclude = [\"lite/strict\"]\nrules = { stale-rewrite = \"error\" }\n";
    let at = |file: &str| {
        let files = json!({"/w/sqlty.toml": config});
        let settings = ask(&json!({"op": "project", "path": "/w", "files": files, "file": file}));
        ask(&json!({
            "op": "analyze", "source": source, "schema": "CREATE TABLE t (d DATE NOT NULL);",
            "dialect": "postgres", "settings": settings["config"],
        }))
    };
    assert_eq!(
        at("/w/app/q.py")["queries"][0]["row_type"],
        "tuple[datetime.date]"
    );
    assert_eq!(at("/w/lite/q.py")["queries"][0]["row_type"], "tuple[str]");
    assert_eq!(at("/w/lite/q.py")["diagnostics"][0]["severity"], "warn");
    assert_eq!(
        at("/w/lite/strict/q.py")["diagnostics"][0]["severity"],
        "error"
    );
}

#[test]
fn the_first_entry_of_the_configuration_types_a_shared_column() {
    let schema = "CREATE TABLE a (id INT PRIMARY KEY); CREATE TABLE b (a_id INT REFERENCES a); CREATE TABLE c (a_id INT REFERENCES a);";
    let config =
        "dialect = \"postgres\"\n\n[types]\n\"c.a_id\" = \"app.C\"\n\"b.a_id\" = \"app.B\"\n";
    let settings = ask(&json!({
        "op": "project", "path": "/w", "files": {"/w/sqlty.toml": config}, "file": "/w/q.py",
    }));
    let source = "q = \"--sql\\nSELECT id FROM a\"\n";
    for read in [
        json!({"config": config}),
        json!({"settings": settings["config"]}),
    ] {
        let mut request = json!({"op": "analyze", "source": source, "schema": schema});
        let given = read.as_object().unwrap().clone();
        request.as_object_mut().unwrap().extend(given);
        assert_eq!(ask(&request)["queries"][0]["row_type"], "tuple[app.C]");
    }
    let config = "[types]\n\"c.a_id\" = \"app.C\"\n[databases.logs]\ninclude = [\"logs\"]\ntypes = { \"b.a_id\" = \"app.Logs\" }\n";
    let settings = ask(&json!({
        "op": "project", "path": "/w", "files": {"/w/sqlty.toml": config}, "file": "/w/logs/q.py",
    }));
    let request = json!({"op": "analyze", "source": source, "schema": schema, "settings": settings["config"]});
    assert_eq!(ask(&request)["queries"][0]["row_type"], "tuple[app.Logs]");
    let answer = ask(&json!({
        "op": "query", "schema": schema, "sql": "SELECT id FROM a",
        "typescript": {"types": {"c.a_id": "C", "b.a_id": "B"}},
    }));
    assert_eq!(answer["columns"][0]["type"], "C", "{answer}");
}

#[test]
fn version_reports_what_the_oldest_allowed_server_lacks() {
    let source = "q = \"--sql\\nMERGE INTO t USING t s ON t.d = s.d WHEN MATCHED THEN DELETE\"\n";
    let gaps = |request: Value| -> Vec<String> {
        let answer = ask(&request);
        answer["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|found| found["rule"] == "unsupported-syntax")
            .map(|found| found["message"].as_str().unwrap().to_string())
            .collect()
    };
    let merge = ["`MERGE` needs PostgreSQL 15; this database allows >=14".to_string()];
    for schema in ["CREATE TABLE t (d DATE NOT NULL);", ""] {
        assert_eq!(
            gaps(
                json!({"op": "analyze", "source": source, "schema": schema, "config": "version = \">=14\""})
            ),
            merge
        );
        assert_eq!(
            gaps(
                json!({"op": "analyze", "source": source, "schema": schema, "settings": {"version": ">=14"}})
            ),
            merge
        );
    }
    assert!(
        gaps(json!({"op": "analyze", "source": source, "config": "version = \">=15\""})).is_empty()
    );
    let bad = ask(&json!({"op": "analyze", "source": "", "config": "version = \"14\""}));
    assert!(
        bad["error"]
            .as_str()
            .unwrap()
            .contains("version must be a specifier"),
        "{bad}"
    );
    let config =
        "version = \">=14\"\n\n[databases.lite]\ndialect = \"sqlite\"\ninclude = [\"lite\"]\n";
    let at = |file: &str| {
        let files = json!({"/w/sqlty.toml": config});
        let settings = ask(&json!({"op": "project", "path": "/w", "files": files, "file": file}));
        gaps(json!({"op": "analyze", "source": source, "settings": settings["config"]}))
    };
    assert_eq!(at("/w/app/q.py"), merge);
    assert!(at("/w/lite/q.py").is_empty());
}

#[test]
fn a_driver_types_ranges_under_the_projects_types() {
    let source = "q = \"--sql\\nSELECT during, days FROM b\"\n";
    let answer = ask(&json!({
        "op": "analyze", "source": source, "dialect": "postgres",
        "schema": "CREATE TABLE b (during tstzrange NOT NULL, days daterange NOT NULL);",
        "config": "driver = \"psycopg\"\n\n[types]\nDATERANGE = \"str\"\n",
    }));
    assert_eq!(
        answer["queries"][0]["row_type"],
        "tuple[psycopg.types.range.Range[datetime.datetime], str]"
    );
}
