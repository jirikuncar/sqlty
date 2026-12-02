//! The `query` op: one query typed and checked, as the ESLint plugin asks.

#![expect(clippy::expect_used, reason = "a bad answer fails the test")]

use serde_json::{json, Value};
use sqlty_wasm::run;

const SCHEMA: &str = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);";

fn ask(request: &Value) -> Value {
    serde_json::from_str(&run(&request.to_string())).expect("JSON")
}

#[test]
fn query_types_bare_sql_and_its_parameters() {
    let sql = "SELECT id, email FROM users WHERE name = $1";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema": SCHEMA}));
    assert_eq!(
        answer,
        json!({
            "returns_rows": true,
            "columns": [
                {"name": "id", "sql_type": "INT", "python_type": "int", "nullable": false, "json": null},
                {"name": "email", "sql_type": "TEXT", "python_type": "str", "nullable": true, "json": null},
            ],
            "params": [{"index": 1, "name": null, "sql_type": "TEXT", "nullable": null}],
            "diagnostics": [],
        })
    );
}

#[test]
fn query_reports_a_parameter_used_as_two_types() {
    let sql = "SELECT id FROM users WHERE id = $1 OR name = $1";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema": SCHEMA}));
    let found = &answer["diagnostics"][0];
    assert_eq!(found["rule"], "rejected-query");
    assert_eq!(
        found["message"],
        "parameter 1 types INT and TEXT cannot be matched"
    );
}

#[test]
fn query_answers_the_labels_of_an_enum_column_as_its_python_type() {
    let schema = "CREATE TYPE mood AS ENUM ('sad', 'ok'); CREATE TABLE t (m mood NOT NULL);";
    let answer = ask(&json!({"op": "query", "sql": "SELECT m FROM t", "schema": schema}));
    assert_eq!(answer["columns"][0]["sql_type"], "MOOD");
    assert_eq!(
        answer["columns"][0]["python_type"],
        "typing.Literal['sad', 'ok']"
    );
}

#[test]
fn query_reports_unknown_names_in_utf16_units() {
    let sql = "SELECT 'é', nme FROM users";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema": SCHEMA}));
    let found = &answer["diagnostics"][0];
    assert_eq!(found["rule"], "unknown-column");
    assert_eq!((&found["start"], &found["end"]), (&json!(12), &json!(15)));
    assert_eq!(found["fix"][0]["replacement"], "name");
}

#[test]
fn query_reports_what_does_not_parse_unless_ignored() {
    let sql = "SELEC 1";
    let answer = ask(&json!({"op": "query", "sql": sql}));
    assert_eq!(answer["diagnostics"][0]["rule"], "unparsed-query");
    assert_eq!(answer["diagnostics"][0]["end"], 7);
    let config = "[rules]\nunparsed-query = \"ignore\"\n";
    let answer = ask(&json!({"op": "query", "sql": sql, "config": config}));
    assert_eq!(answer["diagnostics"], json!([]));
}

#[test]
fn query_reports_columns_that_share_a_name() {
    let sql = "SELECT u.id, v.id FROM users u JOIN users v ON v.id = u.id";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema": SCHEMA}));
    let found = &answer["diagnostics"][0];
    assert_eq!(found["rule"], "duplicate-column");
    assert_eq!(
        (&found["start"], &found["end"]),
        (&json!(0), &json!(sql.len()))
    );
}

#[test]
fn query_of_dml_returns_no_rows() {
    let answer =
        ask(&json!({"op": "query", "sql": "DELETE FROM users WHERE id = $1", "schema": SCHEMA}));
    assert_eq!(answer["returns_rows"], false);
    assert_eq!(answer["columns"], Value::Null);
    assert_eq!(answer["params"][0]["sql_type"], "INT");
}

#[test]
fn query_gives_constants_their_sql_type() {
    let sql = "SELECT 1 AS n, 'a' AS s, true AS b, 1.5 AS d, CASE WHEN true THEN 1 ELSE 2 END AS c";
    let answer = ask(&json!({"op": "query", "sql": sql}));
    let types: Vec<_> = answer["columns"]
        .as_array()
        .expect("columns")
        .iter()
        .map(|c| c["sql_type"].clone())
        .collect();
    assert_eq!(types, ["INT", "TEXT", "BOOLEAN", "DECIMAL", "INT"]);
    let answer =
        ask(&json!({"op": "query", "sql": "SELECT 1.5 AS f, NULL AS z", "dialect": "clickhouse"}));
    assert_eq!(answer["columns"][0]["sql_type"], "DOUBLE");
    assert_eq!(answer["columns"][1]["sql_type"], Value::Null);
}

#[test]
fn query_reuses_a_schema_by_its_key() {
    let sql = "SELECT name FROM users";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema_key": "a"}));
    assert_eq!(answer, json!({"need": "schema"}));
    let answer = ask(&json!({"op": "query", "sql": sql, "schema_key": "a", "schema": SCHEMA}));
    assert_eq!(answer["columns"][0]["sql_type"], "TEXT");
    let answer = ask(&json!({"op": "query", "sql": sql, "schema_key": "a"}));
    assert_eq!(answer["columns"][0]["nullable"], false);
}

#[test]
fn complete_hover_and_signature_read_bare_sql_in_utf16_units() {
    let sql = "SELECT '😀', na, left(name, 3) FROM users";
    let at = |text: &str| {
        sql[..sql.find(text).expect("in sql")]
            .encode_utf16()
            .count()
    };
    let complete =
        ask(&json!({"op": "complete", "sql": sql, "schema": SCHEMA, "offset": at(", left")}));
    assert_eq!(
        (&complete["start"], &complete["end"]),
        (&json!(at("na")), &json!(at(", left")))
    );
    assert_eq!(complete["items"][0]["label"], "name");
    let hover =
        ask(&json!({"op": "hover", "sql": sql, "schema": SCHEMA, "offset": at("users") + 1}));
    assert_eq!(hover["start"], at("users"));
    let signature =
        ask(&json!({"op": "signature", "sql": sql, "schema": SCHEMA, "offset": at("3)")}));
    assert_eq!(signature["active_parameter"], 1);
}

#[test]
fn complete_offers_statements_in_an_empty_query() {
    let complete = ask(&json!({"op": "complete", "sql": "", "offset": 0}));
    assert_eq!(complete["items"][0]["label"], "SELECT … FROM …");
}

#[test]
fn severities_are_those_the_config_sets() {
    let config = "[rules]\ncolumn-name-mismatch = \"ignore\"\nnullable-mismatch = \"warn\"\n";
    let answer = ask(&json!({"op": "severities", "config": config}));
    let severities = &answer["severities"];
    assert_eq!(severities["column-name-mismatch"], "ignore");
    assert_eq!(severities["nullable-mismatch"], "warn");
    assert_eq!(severities["column-count-mismatch"], "error");
}

#[test]
fn query_answers_the_shape_of_json_the_query_builds() {
    let sql = "SELECT json_build_object('id', id, 'email', email) AS j, json_agg(name) AS names, \
               jsonb_object_agg(name, id) AS ids, '{}'::json AS doc FROM users GROUP BY id";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema": SCHEMA}));
    let shapes: Vec<&Value> = answer["columns"]
        .as_array()
        .expect("columns")
        .iter()
        .map(|column| &column["json"])
        .collect();
    assert_eq!(
        shapes,
        [
            &json!({"object": [
                {"name": "id", "value": {"shape": "number", "nullable": false}, "optional": false},
                {"name": "email", "value": {"shape": "string", "nullable": true}, "optional": false},
            ]}),
            &json!({"array": {"shape": "string", "nullable": false}}),
            &json!({"map": {"shape": "number", "nullable": false}}),
            &json!({"object": []}),
        ]
    );
}

#[test]
fn query_answers_json_literals_as_their_shape() {
    let sql = "SELECT 'null'::json AS n, 'true'::json AS b, '[]'::json AS e";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema": SCHEMA}));
    let shapes: Vec<&Value> = answer["columns"]
        .as_array()
        .expect("columns")
        .iter()
        .map(|column| &column["json"])
        .collect();
    assert_eq!(
        shapes,
        [
            &json!("null"),
            &json!("boolean"),
            &json!({"array": {"shape": "any", "nullable": false}}),
        ]
    );
}

#[test]
fn query_reports_the_values_a_parameter_rejects() {
    let schema = "CREATE TYPE species AS ENUM ('dog', 'cat');
        CREATE TABLE pet (age INT NOT NULL, species species NOT NULL, doc JSONB, tags TEXT[], kind TEXT CHECK (kind IN ('a', 'b')));";
    let sql = "INSERT INTO pet (age, species, doc, tags, kind) VALUES ($1, $2, $3, $4, $5)";
    let text = |text: &str| json!({"text": text});
    let messages = |values: Value| {
        let answer = ask(&json!({"op": "query", "sql": sql, "schema": schema, "values": values}));
        answer["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .map(|found| {
                (
                    found["param"].as_u64().expect("param"),
                    found["message"].as_str().expect("message").to_string(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        messages(json!([
            [text("42"), text("forty")],
            [{"null": true}],
            [text("{}"), text("dog")],
            [text("{a}"), text("[1:1]={1}"), text("[1]")],
            [text("[1]")],
        ])),
        [
            (
                1,
                "parameter 1 is 'forty', which is not valid input for integer"
            ),
            (2, "parameter 2 is not nullable, got null"),
            (3, "parameter 3 is 'dog', which is not valid JSON"),
            (4, "parameter 4 is '[1]', which is no array literal"),
            (5, "parameter 5 is '[1]', not one of 'a', 'b'"),
        ]
        .map(|(param, message)| (param, message.to_string()))
    );
    assert_eq!(
        messages(
            json!([[text("-7")], [text("cat"), text("lizard")], [text("\"dog\"")], [], [{"null": true}]])
        ),
        [(
            2,
            "parameter 2 is 'lizard', not one of 'cat', 'dog'".to_string()
        )]
    );
}

#[test]
fn query_takes_any_value_for_a_cast_parameter() {
    let sql = "SELECT $1::int";
    let answer = ask(&json!({"op": "query", "sql": sql, "values": [[{"text": "forty"}]]}));
    assert_eq!(answer["diagnostics"], json!([]));
}

#[test]
fn query_judges_value_text_on_postgres_only_and_unless_ignored() {
    let schema = "CREATE TABLE t (n INT NOT NULL);";
    let sql = "INSERT INTO t (n) VALUES (?)";
    let values = json!([[{"text": "forty"}, {"null": true}]]);
    let answer = ask(
        &json!({"op": "query", "sql": sql, "schema": schema, "dialect": "mysql", "values": values}),
    );
    assert_eq!(
        answer["diagnostics"][0]["message"],
        "parameter 1 is not nullable, got null"
    );
    let config = "[rules]\n\"param-type-mismatch\" = \"ignore\"\n";
    let answer = ask(
        &json!({"op": "query", "sql": sql, "schema": schema, "dialect": "mysql", "config": config, "values": values}),
    );
    assert_eq!(answer["diagnostics"], json!([]));
}
