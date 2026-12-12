//! The analysis of a module: its queries, diagnostics, fixes, formatting, the breaking
//! changes a schema change makes, and the editor features in Language Server Protocol JSON.

#![expect(clippy::unwrap_used, reason = "a malformed answer fails the test")]

use serde_json::{json, Value};
use sqlty_wasm::run;
use std::collections::BTreeSet;

const STRUCT: u64 = 22;
const MODULE: u64 = 9;
const SCHEMA: &str = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);";

fn ask(request: &Value) -> Value {
    serde_json::from_str(&run(&request.to_string())).unwrap()
}

fn analyze(source: &str) -> Value {
    ask(&json!({"op": "analyze", "source": source, "schema": SCHEMA, "dialect": "postgres"}))
}

fn tokens(source: &str, schema: &str) -> Vec<(u64, u64, u64, String)> {
    let legend = ask(&json!({"op": "legend"}));
    let answer = ask(&json!({"op": "tokens", "source": source, "schema": schema}));
    let (mut line, mut start) = (0, 0);
    answer["data"]
        .as_array()
        .unwrap()
        .chunks(5)
        .map(|token| {
            let delta = token[0].as_u64().unwrap();
            start = token[1].as_u64().unwrap() + if delta == 0 { start } else { 0 };
            line += delta;
            let kind = &legend["tokenTypes"][usize::try_from(token[3].as_u64().unwrap()).unwrap()];
            (
                line,
                start,
                token[2].as_u64().unwrap(),
                kind.as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn rules_of(source: &str) -> Vec<String> {
    let answer = analyze(source);
    let diagnostics = answer["diagnostics"].as_array().unwrap();
    diagnostics
        .iter()
        .map(|found| format!("{}:{}", found["line"], found["rule"].as_str().unwrap()))
        .collect()
}

#[test]
fn analyze_types_each_query_and_its_parameters() {
    let source = "q = \"--sql\\nSELECT id, email FROM users WHERE name = %s\"\n";
    let answer = analyze(source);
    assert_eq!(
        answer["queries"],
        json!([{
            "line": 1,
            "sql": "--sql\nSELECT id, email FROM users WHERE name = %s",
            "row_type": "tuple[int, str | None]",
            "columns": [
                {"name": "id", "type": "int", "sql_type": "INT", "type_rule": null, "nullability_rule": null},
                {"name": "email", "type": "str | None", "sql_type": "TEXT", "type_rule": null, "nullability_rule": null},
            ],
            "params": [{"index": 1, "name": null, "type": "str", "sql_type": "TEXT", "nullable": null}],
        }])
    );
    assert_eq!(
        answer["rewritten"],
        "from sqlty import SQL\nq = SQL[tuple[int, str | None], tuple[str | None]](\"--sql\\nSELECT id, email FROM users WHERE name = %s\")\n"
    );
    let found = tokens(source, SCHEMA);
    assert_eq!(found[0], (0, 5, 5, "comment".to_string()));
    assert_eq!(found[1], (0, 12, 6, "keyword".to_string()));
}

#[test]
fn tokens_of_a_long_line_count_utf16_units() {
    let source = format!(
        "é = \"--sql\\nSELECT 'ü', {}\"\n",
        vec!["1"; 50_000].join(", ")
    );
    let found = tokens(&source, "");
    assert_eq!(found.len(), 3 + 50_000);
    assert_eq!(found[2], (0, 19, 3, "string".to_string()));
    assert_eq!(found[3], (0, 24, 1, "number".to_string()));
}

#[test]
fn tokens_are_those_of_the_source_when_a_query_is_sent() {
    let source = "q = \"--sql\\nSELECT id FROM users WHERE id = 1\"\n";
    let request = json!({"op": "tokens", "source": source, "schema": SCHEMA, "sql": "SELECT 1"});
    assert_eq!(
        ask(&request),
        ask(&json!({"op": "tokens", "source": source, "schema": SCHEMA}))
    );
}

#[test]
fn analyze_reports_diagnostics_in_utf16_units() {
    let source = "é = SQL[tuple[str]](\"--sql\\nSELECT nme FROM users\")\n";
    let answer = analyze(source);
    assert_eq!(
        answer["diagnostics"],
        json!([{
            "rule": "unknown-column",
            "message": "column `nme` does not exist in `users`; did you mean `name`?",
            "severity": "error",
            "line": 1,
            "start": 35,
            "end": 38,
            "fix": [{"start": 35, "end": 38, "replacement": "name"}],
        }])
    );
    let source = "é = SQL[tuple[int]](\"--sql\\nSELECT id FROM users u, users v\")\n";
    let answer = analyze(source);
    assert_eq!(
        answer["diagnostics"]
            .as_array()
            .and_then(|found| found.iter().find(|d| d["rule"] == "ambiguous-column"))
            .map(|found| &found["related"]),
        Some(&json!([
            {"start": 43, "end": 50, "message": "column `id` is here"},
            {"start": 52, "end": 59, "message": "column `id` is here"},
        ]))
    );
}

#[test]
fn complete_and_hover_at_a_utf16_offset() {
    let source = "é = \"--sql\\nSELECT na FROM users\"";
    let cursor = source.find(" FROM").unwrap() - 1;
    let complete = ask(
        &json!({"op": "complete", "source": source, "schema": SCHEMA, "dialect": "postgres", "offset": cursor}),
    );
    assert_eq!(
        complete["items"][0]["textEdit"]["range"]["start"],
        json!({"line": 0, "character": cursor - 2})
    );
    assert_eq!(complete["items"][0]["label"], "name");
    assert_eq!(complete["items"][0]["detail"], "TEXT NOT NULL");
    let hover = ask(
        &json!({"op": "hover", "source": source, "schema": SCHEMA, "dialect": "postgres", "offset": cursor + 8}),
    );
    assert_eq!(
        hover["contents"]["value"],
        "Table `public.users`\n- `id` `INT NOT NULL`\n- `name` `TEXT NOT NULL`\n- `email` `TEXT NULL`"
    );
    assert_eq!(hover["range"]["start"]["character"], cursor + 6);
}

#[test]
fn signature_help_names_the_active_parameter() {
    let source = "é = \"--sql\\nSELECT left(name, 3) FROM users\"";
    let cursor = source.find('3').unwrap() - 1;
    let answer = ask(
        &json!({"op": "signature", "source": source, "schema": SCHEMA, "dialect": "postgres", "offset": cursor}),
    );
    assert_eq!(
        answer,
        json!({
            "signatures": [{
                "label": "left(string: text, n: integer) -> text",
                "documentation": {
                    "kind": "markdown",
                    "value": "[Documentation](https://www.postgresql.org/docs/19/functions-string.html#FUNCTIONS-STRING-OTHER)",
                },
                "parameters": [{"label": [5, 17]}, {"label": [19, 29]}],
            }],
            "activeSignature": 0,
            "activeParameter": 1,
        })
    );
    let more = "q = \"--sql\\nSELECT left(name, 3, 4)\"";
    let past = ask(&json!({"op": "signature", "source": more, "offset": more.find('4').unwrap()}));
    assert_eq!(past["activeParameter"], 2);
    let outside =
        ask(&json!({"op": "signature", "source": source, "dialect": "postgres", "offset": 0}));
    assert_eq!(outside, Value::Null);
}

#[test]
fn outside_a_query_nothing_completes() {
    let answer =
        ask(&json!({"op": "complete", "source": "x = 1", "dialect": "sqlite", "offset": 2}));
    assert_eq!(answer, Value::Null);
}

#[test]
fn param_types_are_written_by_rewrite_and_fix_all() {
    let source = "q = \"--sql\\nSELECT name FROM users WHERE id = %(id)s\"\n";
    let answer = ask(&json!({
        "op": "analyze", "source": source, "schema": SCHEMA, "dialect": "postgres",
    }));
    let expected = "import typing\nfrom sqlty import SQL\n\n\n# sqlty: generated\n\
        class QParams(typing.TypedDict):\n    id: int | None\n\n\n\
        q = SQL[tuple[str], QParams](\"--sql\\nSELECT name FROM users WHERE id = %(id)s\")\n";
    assert_eq!(answer["rewritten"], expected);
    assert_eq!(answer["fixed"], expected);
    let answer = analyze(expected);
    assert_eq!(answer["stripped"], source);
    let answer = ask(&json!({
        "op": "analyze", "source": source, "schema": SCHEMA, "dialect": "postgres",
        "config": "param-types = false",
    }));
    let expected =
        "from sqlty import SQL\nq = SQL[tuple[str]](\"--sql\\nSELECT name FROM users WHERE id = %(id)s\")\n";
    assert_eq!(answer["rewritten"], expected);
}

#[test]
fn analyze_gives_quick_fixes_and_what_fix_and_strip_make() {
    let source = "é = \"--sql\\nSELECT id FROM users\"\n";
    let answer = analyze(source);
    assert_eq!(answer["diagnostics"][0]["rule"], "stale-rewrite");
    assert_eq!(
        answer["diagnostics"][0]["fix"],
        json!([
            {"start": 0, "end": 0, "replacement": "from sqlty import SQL\n"},
            {"start": 4, "end": 33, "replacement": "SQL[tuple[int]](\"--sql\\nSELECT id FROM users\")"},
        ])
    );
    let fixed = "from sqlty import SQL\né = SQL[tuple[int]](\"--sql\\nSELECT id FROM users\")\n";
    assert_eq!(answer["fixed"], fixed);
    let answer = analyze(fixed);
    assert_eq!(answer["stripped"], source);
    assert_eq!(answer["diagnostics"], json!([]));
}

#[test]
fn format_lays_out_the_query_strings_in_the_configured_dialect() {
    let source = "q = \"\"\"--sql\nselect id,name from users where id=?\"\"\"\n";
    let answer = ask(
        &json!({"op": "format", "source": source, "dialect": "postgres", "config": "dialect = \"sqlite\""}),
    );
    assert_eq!(
        answer["formatted"],
        "q = \"\"\"--sql\nselect\n    id,\n    name\nfrom users\nwhere id = ?\"\"\"\n"
    );
}

#[test]
fn each_column_names_the_inference_rules_that_typed_it() {
    let source = "q = \"--sql\\nSELECT SUM(id) AS total FROM users\"\n";
    let answer = analyze(source);
    let column = &answer["queries"][0]["columns"][0];
    assert_eq!(column["type_rule"]["id"], "postgres.aggregate.sum-integers");
    assert!(column["type_rule"]["reference"]
        .as_str()
        .unwrap()
        .contains("PostgreSQL"));
    assert!(!column["type_rule"]["reasoning"]
        .as_str()
        .unwrap()
        .is_empty());
}

#[test]
fn analyze_checks_row_types_helpers_and_driver_calls() {
    let source = r#"import psycopg
from typing import Annotated, Literal, TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int
    email: str

def run[T](q: Annotated[str, SQL], t: type[T], params=()) -> list[T]: ...

def find(conn: psycopg.Connection, order: Literal["id", "nme"]):
    SQL[User]("--sql\nSELECT id, email FROM users")
    run("SELECT id, email FROM users WHERE id = 1", User)
    conn.execute("SELECT id FROM users WHERE id = %s AND name = %s", (1,))
    run("SELECT id FROM users ORDER BY " + order, int)
"#;
    assert_eq!(
        rules_of(source),
        [
            "12:nullable-mismatch",
            "13:nullable-mismatch",
            "14:param-count-mismatch",
            "15:unknown-column",
        ]
    );
}

#[test]
fn analyze_checks_a_composed_driver_call_query() {
    let source = r#"import psycopg
from psycopg import sql

def find(conn: psycopg.Connection, column: str):
    conn.execute(sql.SQL("SELECT {} FROM users").format(sql.Identifier("nme")))
    conn.execute("SELECT id FROM users WHERE " + "nme = 1")
    conn.execute(sql.SQL("SELECT {} FROM users").format(sql.SQL(column)))
"#;
    assert_eq!(
        rules_of(source),
        ["5:unknown-column", "6:unknown-column", "7:unchecked-query"]
    );
}

#[test]
fn analyze_honours_ignore_comments() {
    let source = "q = SQL[tuple[str]](\"--sql\\nSELECT nme FROM users\")  # sqlty: ignore\n\
                  n = 1  # sqlty: ignore[unknown-column]\n";
    assert_eq!(rules_of(source), ["2:unused-ignore"]);
}

#[test]
fn analyze_reads_a_source_that_does_not_parse() {
    let source = "q = SQL[tuple[str]](\"--sql\\nSELECT nme FROM users\")\ndef broken(:\n";
    assert_eq!(rules_of(source), ["1:unknown-column"]);
}

#[test]
fn each_variant_of_a_query_built_in_branches_is_checked_unless_preview_is_off() {
    let source = "from typing import Annotated, LiteralString\nfrom sqlty import SQL\n\n\
        def run[T](q: Annotated[LiteralString, SQL], t: type[T], /) -> list[T]: ...\n\n\
        def find(active: bool):\n    column = \"id\" if active else \"nme\"\n    \
        return run(\"SELECT \" + column + \" FROM users\", int)\n";
    let rules = |config: &str| -> Vec<String> {
        let answer = ask(&json!({
            "op": "analyze", "source": source, "schema": SCHEMA, "dialect": "postgres",
            "config": config,
        }));
        let diagnostics = answer["diagnostics"].as_array().unwrap();
        let rule = |found: &Value| found["rule"].as_str().unwrap().to_string();
        diagnostics.iter().map(rule).collect()
    };
    assert_eq!(rules(""), ["unknown-column"]);
    assert_eq!(rules("preview = true"), ["unknown-column"]);
    assert_eq!(rules("preview = false"), Vec::<String>::new());
    assert_eq!(rules("max-query-variants = 1"), Vec::<String>::new());
}

#[test]
fn hover_outside_a_query_is_null() {
    let answer =
        ask(&json!({"op": "hover", "source": "x = 1", "offset": 99, "dialect": "postgres"}));
    assert_eq!(answer, Value::Null);
}

#[test]
fn sqruff_findings_are_reported_when_enabled() {
    let source = "q = SQL[tuple[int]](\"--sql\\nSELECT id FROM users WHERE name = NULL\")\n";
    let answer = ask(&json!({
        "op": "analyze", "source": source, "schema": SCHEMA, "dialect": "postgres",
        "config": "[rules]\nsqruff = \"warn\"",
    }));
    let rules: Vec<_> = answer["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| &found["rule"])
        .collect();
    assert_eq!(rules, [&json!("sqruff")]);
}

#[test]
fn a_field_one_query_needs_optional_is_not_redundant() {
    let schema = "CREATE TABLE coupons (id INTEGER PRIMARY KEY, owner_id INTEGER);";
    let source = "from typing import Annotated, LiteralString, TypedDict\nfrom sqlty import SQL\n\n\
        def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...\n\n\
        class Coupon(TypedDict):\n    id: int\n    owner_id: int | None\n\n\
        mine = fetch_all(\"SELECT id, owner_id FROM coupons WHERE owner_id = %(owner)s\", Coupon)\n\
        any_ = fetch_all(\"SELECT id, owner_id FROM coupons\", Coupon)\n";
    let answer = ask(&json!({
        "op": "analyze", "source": source, "schema": schema, "dialect": "postgres",
        "config": "[rules]\nredundant-optional = \"error\"",
    }));
    assert_eq!(answer["diagnostics"], json!([]));
}

#[test]
fn parameters_stored_in_a_column_know_if_they_take_none() {
    let source = "q = \"--sql\\nINSERT INTO users (id, name, email) VALUES (%s, %s, %s)\"\n";
    let answer = analyze(source);
    let nullable: Vec<_> = answer["queries"][0]["params"]
        .as_array()
        .unwrap()
        .iter()
        .map(|param| &param["nullable"])
        .collect();
    assert_eq!(nullable, [&json!(false), &json!(false), &json!(true)]);
}

#[test]
fn an_offset_past_the_end_is_the_end() {
    let source = "é = \"--sql\\nSELECT * FROM \"";
    let end = source.encode_utf16().count();
    let at = |op: &str, offset: usize| {
        ask(&json!({
            "op": op, "source": source, "schema": SCHEMA, "dialect": "postgres", "offset": offset,
        }))
    };
    assert_eq!(at("complete", end - 1)["items"][0]["label"], "users");
    for op in ["complete", "hover"] {
        assert_eq!(at(op, end + 10_000), Value::Null);
    }
}

#[test]
fn every_highlight_and_candidate_kind_has_a_name() {
    let source = "q = \"--sql\\nWITH c AS (SELECT 1) SELECT 'a', 1 + $1, now() FROM \"";
    let colored = "q = \"--sql\\nWITH c AS (SELECT 1 AS x) SELECT 'a', 1 + $1, now(), u.id::int, c.x FROM public.users u, v, c\"";
    let kinds: BTreeSet<_> = tokens(
        colored,
        &format!("{SCHEMA}\nCREATE VIEW v AS SELECT id FROM users;"),
    )
    .into_iter()
    .map(|(.., kind)| kind)
    .collect();
    assert_eq!(
        kinds,
        [
            "class",
            "comment",
            "function",
            "interface",
            "keyword",
            "namespace",
            "number",
            "operator",
            "parameter",
            "property",
            "string",
            "type",
            "variable",
        ]
        .map(String::from)
        .into()
    );
    let complete = ask(&json!({
        "op": "complete", "source": source, "offset": source.len() - 1,
        "schema": format!("{SCHEMA}\nCREATE VIEW v AS SELECT id FROM users;"), "dialect": "postgres",
    }));
    let kinds: BTreeSet<_> = complete["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| found["kind"].as_u64().unwrap())
        .collect();
    assert_eq!(kinds, [STRUCT, MODULE].into());
    let source = "q = \"--sql\\nSELECT 1 FROM users JOIN \"";
    let schema =
        format!("{SCHEMA}\nCREATE TABLE posts (id INT, user_id INT REFERENCES users (id));");
    let complete = ask(&json!({
        "op": "complete", "source": source, "offset": source.len() - 1, "schema": schema, "dialect": "postgres",
    }));
    assert_eq!(complete["items"][0]["kind"], STRUCT);
    let source = "q = \"--sql\\nSELECT uppe\"";
    let complete = ask(&json!({
        "op": "complete", "source": source, "offset": source.len() - 1, "dialect": "postgres",
    }));
    assert_eq!(complete["items"][0]["kind"], 3);
    let source = "q = \"--sql\\nSEL\"";
    let complete = ask(&json!({
        "op": "complete", "source": source, "offset": source.len() - 1, "dialect": "postgres",
    }));
    assert_eq!(complete["items"][0]["kind"], 15);
    let source = "q = \"--sql\\nSELECT id FROM users ORDER BY \"";
    let complete = ask(&json!({
        "op": "complete", "source": source, "offset": source.len() - 1, "schema": SCHEMA, "dialect": "postgres",
    }));
    assert_eq!(complete["items"][0]["kind"], 5);
    let source = "q = \"--sql\\nSELECT id FROM users WHERE name IN ('\"";
    let complete = ask(&json!({
        "op": "complete", "source": source, "offset": source.len() - 1,
        "schema": "CREATE TABLE users (id INT, name TEXT CHECK (name IN ('ann')));", "dialect": "postgres",
    }));
    assert_eq!(complete["items"][0]["kind"], 20);
}

#[test]
fn analyze_keeps_what_ignore_comments_suppress() {
    let source = "q = \"--sql\\nSELECT * FROM users\"  # sqlty: ignore\n";
    let answer = analyze(source);
    assert_eq!(answer["diagnostics"], json!([]));
    assert_eq!(answer["fixed"], source);

    let broken = "q = \"--sql\\nSELECT 1 FROM\"{}\ndef f(:\n";
    let rules = |source: String| {
        let answer = ask(&json!({"op": "analyze", "source": source, "dialect": "postgres"}));
        answer["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|found| found["rule"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(rules(broken.replace("{}", "")), ["unparsed-query"]);
    assert!(rules(broken.replace("{}", "  # sqlty: ignore")).is_empty());
}

#[test]
fn breaking_reports_what_the_schema_change_adds() {
    let source = "a = \"--sql\\nSELECT email FROM users\"\nb = SQL[tuple[str | None]](\"--sql\\nSELECT name FROM users\")\nc = \"--sql\\nSELECT nme FROM users\"\n";
    let after = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);";
    let answer = ask(&json!({
        "op": "breaking", "source": source, "schema": after, "before": SCHEMA, "dialect": "postgres",
    }));
    let found: Vec<_> = answer["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| {
            (
                found["line"].as_u64().unwrap(),
                found["rule"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(found, [(1, "unknown-column")]);
}

#[test]
fn breaking_without_a_before_schema_reports_every_schema_error() {
    let source = "q = \"--sql\\nSELECT nme FROM users\"\n";
    let answer =
        ask(&json!({"op": "breaking", "source": source, "schema": SCHEMA, "dialect": "postgres"}));
    assert_eq!(answer["diagnostics"][0]["rule"], "unknown-column");
}

#[test]
fn definition_finds_a_name_in_the_query_or_in_its_schema_file() {
    let source = "é = \"--sql\\nWITH c AS (SELECT 1) SELECT * FROM c, users\"";
    let at = |text: &str| source[..source.rfind(text).unwrap()].encode_utf16().count();
    let schema = format!("CREATE TABLE posts (id INT);\n{SCHEMA}");
    let definition = |offset: usize| {
        ask(&json!({
            "op": "definition", "source": source, "schema": schema, "offset": offset,
            "uri": "file:///q.py", "schema_files": [["file:///a.sql", 0], ["file:///b.sql", 29]],
        }))
    };
    assert_eq!(
        definition(at("c,")),
        json!({"uri": "file:///q.py", "range": {
            "start": {"line": 0, "character": at("c AS")},
            "end": {"line": 0, "character": at("c AS") + 1},
        }})
    );
    let users = definition(at("users"));
    assert_eq!(users["uri"], "file:///b.sql");
    assert_eq!(users["range"]["start"], json!({"line": 0, "character": 13}));
    assert_eq!(definition(0), Value::Null);
    let sql = "WITH c AS (SELECT 1) SELECT * FROM c";
    let bare = ask(&json!({"op": "definition", "sql": sql, "offset": sql.len() - 1}));
    assert_eq!(bare["range"]["start"], json!({"line": 0, "character": 5}));
}

#[test]
fn diagnostics_become_those_of_the_language_server_with_their_quick_fixes() {
    let source = "é = SQL[tuple[str]](\"--sql\\nSELECT nme FROM users\")\n";
    let found = analyze(source)["diagnostics"].clone();
    let answer = ask(
        &json!({"op": "diagnostics", "source": source, "diagnostics": found, "uri": "file:///q.py"}),
    );
    let range = json!({"start": {"line": 0, "character": 35}, "end": {"line": 0, "character": 38}});
    assert_eq!(
        answer["diagnostics"][0],
        json!({
            "range": range,
            "severity": 1,
            "code": "unknown-column",
            "codeDescription": {"href": "https://sqlty.kuncar.dev/reference/rules/unknown-column/"},
            "source": "sqlty",
            "message": "column `nme` does not exist in `users`; did you mean `name`?",
        })
    );
    assert_eq!(answer["actions"][0]["title"], "Fix unknown-column");
    assert_eq!(
        answer["actions"][0]["diagnostics"][0],
        answer["diagnostics"][0]
    );
    assert_eq!(
        answer["actions"][0]["edit"]["documentChanges"][0]["edits"],
        json!([{"range": range, "newText": "name"}])
    );
    let answer = ask(&json!({"op": "diagnostics", "source": "x", "diagnostics": [
        {"rule": "unused-cte", "message": "m", "severity": "warn", "start": 0, "end": 1,
         "related": [{"start": 0, "end": 1, "message": "r"}]},
    ]}));
    assert_eq!(
        answer["diagnostics"][0]["relatedInformation"][0]["message"],
        "r"
    );
    assert_eq!(answer["diagnostics"][0]["tags"], json!([1]));
    assert_eq!(answer["diagnostics"][0]["severity"], 2);
    assert_eq!(answer["actions"], json!([null]));
    let answer = ask(&json!({"op": "diagnostics", "uri": "not a uri"}));
    assert_eq!(answer, json!({"error": "not a URI: not a uri"}));
}

#[test]
fn drivers_answers_the_go_definitions() {
    let answer = ask(&json!({"op": "drivers"}));
    let sqlx = answer["drivers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|driver| driver["name"] == "sqlx")
        .unwrap();
    let named = sqlx["calls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|call| call["id"] == "go.sqlx.named")
        .unwrap();
    assert_eq!(named["behaviours"], json!(["named-params"]));
    assert_eq!(named["packages"], json!(["github.com/jmoiron/sqlx"]));
}
