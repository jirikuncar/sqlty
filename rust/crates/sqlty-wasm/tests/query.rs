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
                {"name": "id", "sql_type": "INT", "nullable": false, "json": null, "type": "int"},
                {"name": "email", "sql_type": "TEXT", "nullable": true, "json": null, "type": "str"},
            ],
            "params": [{"index": 1, "name": null, "sql_type": "TEXT", "nullable": null, "type": "str"}],
            "diagnostics": [],
            "dialect": "postgres",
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
        "PostgreSQL cannot match parameter 1 types INT and TEXT"
    );
}

#[test]
fn query_reports_what_the_oldest_allowed_server_lacks() {
    let sql = "SELECT pg_start_backup('x') AS l, regexp_count(name, 'a') AS n FROM users";
    let found = |settings: Value| -> Vec<(String, String)> {
        let answer =
            ask(&json!({"op": "query", "sql": sql, "schema": SCHEMA, "settings": settings}));
        answer["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .map(|found| {
                let (start, end) = (
                    found["start"].as_u64().expect("start"),
                    found["end"].as_u64().expect("end"),
                );
                (
                    found["message"].as_str().expect("message").to_string(),
                    sql[usize::try_from(start).expect("offset")
                        ..usize::try_from(end).expect("offset")]
                        .to_string(),
                )
            })
            .filter(|(message, _)| message.contains("this database allows"))
            .collect()
    };
    assert_eq!(
        found(json!({"version": ">=14"})),
        [
            (
                "function `pg_start_backup` was removed in PostgreSQL 15; this database allows >=14".to_string(),
                "pg_start_backup".to_string()
            ),
            (
                "function `regexp_count` needs PostgreSQL 15; this database allows >=14".to_string(),
                "regexp_count".to_string()
            ),
        ]
    );
    assert_eq!(found(json!({"version": ">=14,<15"})).len(), 1);
    assert!(found(json!({})).is_empty());
}

#[test]
fn query_answers_the_labels_of_an_enum_column_as_its_python_type() {
    let schema = "CREATE TYPE mood AS ENUM ('sad', 'ok'); CREATE TABLE t (m mood NOT NULL);";
    let answer = ask(&json!({"op": "query", "sql": "SELECT m FROM t", "schema": schema}));
    assert_eq!(answer["columns"][0]["sql_type"], "MOOD");
    assert_eq!(answer["columns"][0]["type"], "typing.Literal['sad', 'ok']");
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
fn statements_are_read_on_their_own() {
    let asked = |sql: &str| ask(&json!({"op": "query", "sql": sql, "schema": SCHEMA}));
    let rules = |answer: &Value| -> Vec<String> {
        let found = answer["diagnostics"].as_array().unwrap();
        found
            .iter()
            .map(|d| d["rule"].as_str().unwrap().to_string())
            .collect()
    };
    let answer = asked("SELECT id FROM users; ALTER SEQUENCE s OWNED BY users.id");
    assert_eq!(
        (rules(&answer), &answer["returns_rows"]),
        (vec![], &json!(true))
    );
    assert_eq!(answer["columns"][0]["name"], "id");
    let answer = asked("SELECT nope FROM users; SELEC 1");
    assert_eq!(rules(&answer), ["unparsed-query", "unknown-column"]);
    let answer = asked("ALTER SEQUENCE s OWNED BY users.id");
    assert_eq!(
        (rules(&answer), &answer["returns_rows"]),
        (vec![], &json!(false))
    );
    let answer = asked("SELEC 1; SELECT nope FROM users");
    assert_eq!(
        (rules(&answer), &answer["returns_rows"]),
        (vec!["unparsed-query".to_string()], &json!(true))
    );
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
    assert_eq!(answer["dialect"], "clickhouse");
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
fn query_reuses_a_schema_by_its_key_with_typescript_column_types() {
    let types: serde_json::Map<String, Value> = (0..8)
        .map(|n| (format!("users.c{n}"), json!(format!("T{n}"))))
        .collect();
    let request = json!({"op": "query", "sql": "SELECT name FROM users", "schema_key": "ts", "typescript": {"types": types}});
    let mut first = request.clone();
    first["schema"] = json!(SCHEMA);
    ask(&first);
    for _ in 0..10 {
        assert_eq!(ask(&request)["columns"][0]["type"], "string");
    }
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
    let position = |at: usize| json!({"line": 0, "character": at});
    assert_eq!(
        complete["items"][0]["textEdit"]["range"],
        json!({"start": position(at("na")), "end": position(at(", left"))})
    );
    assert_eq!(complete["items"][0]["label"], "name");
    let hover =
        ask(&json!({"op": "hover", "sql": sql, "schema": SCHEMA, "offset": at("users") + 1}));
    assert_eq!(hover["range"]["start"], position(at("users")));
    let signature =
        ask(&json!({"op": "signature", "sql": sql, "schema": SCHEMA, "offset": at("3)")}));
    assert_eq!(signature["activeParameter"], 1);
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
fn suppress_keeps_what_go_comments_leave() {
    let config = "[rules]\nunused-ignore = \"warn\"\n";
    let answer = ask(&json!({
        "op": "suppress",
        "config": config,
        "comments": [[1, "// sqlty: ignore[unknown-table]"], [3, "// sqlty: ignore"]],
        "found": [[1, "unknown-table"], [2, "unknown-table"]],
    }));
    assert_eq!(answer["kept"], json!([1]));
    assert_eq!(
        answer["unused"],
        json!([{"comment": 1, "message": "'// sqlty: ignore' suppresses no diagnostic"}])
    );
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
fn query_answers_typescript_types_by_driver() {
    let schema = "CREATE TYPE mood AS ENUM ('sad', 'ok'); CREATE TYPE odd AS ENUM ('a\\b', 'it''s'); CREATE TABLE t (m mood NOT NULL, ms mood[] NOT NULL, k TEXT NOT NULL CHECK (k IN ('a', 'b')), ks TEXT[] NOT NULL, d INTERVAL NOT NULL, big BIGINT, n NUMERIC(10, 2) NOT NULL, ns NUMERIC[] NOT NULL, nn INT[][] NOT NULL, at TIMESTAMPTZ NOT NULL, doc JSONB, b BOOLEAN NOT NULL, raw BYTEA NOT NULL, odd odd NOT NULL);";
    let cases = [
        ("m", "'sad' | 'ok'", "'sad' | 'ok'"),
        ("ms", "string", "('sad' | 'ok')[]"),
        ("k", "'a' | 'b'", "'a' | 'b'"),
        ("ks", "string[]", "string[]"),
        (
            "d",
            "import(\"postgres-interval\").IPostgresInterval",
            "string",
        ),
        (
            "ARRAY[d]",
            "import(\"postgres-interval\").IPostgresInterval[]",
            "string[]",
        ),
        ("big", "string | null", "string | null"),
        ("n", "string", "string"),
        ("ns", "number[]", "string[]"),
        ("nn", "number[][]", "number[][]"),
        ("at", "Date", "Date"),
        ("doc", "unknown | null", "unknown | null"),
        ("1 AS \"two words\"", "number", "number"),
        ("b", "boolean", "boolean"),
        ("NULL AS x", "unknown | null", "unknown | null"),
        ("raw", "Buffer", "Buffer"),
        ("odd", "string", "string"),
        ("'null'::json AS j", "null", "null"),
        ("'true'::json AS j", "boolean", "boolean"),
    ];
    for (expression, pg, postgres) in cases {
        let typed = |driver: &str| {
            let request = json!({"op": "query", "sql": format!("SELECT {expression} FROM t"), "schema": schema, "typescript": {"driver": driver}});
            ask(&request)["columns"][0]["type"].clone()
        };
        assert_eq!(
            [typed("pg"), typed("postgres")],
            [json!(pg), json!(postgres)],
            "{expression}"
        );
    }
}

#[test]
fn query_answers_typescript_types_by_the_driver_of_the_dialect() {
    let mysql = "CREATE TABLE t (flag TINYINT(1) NOT NULL, big BIGINT UNSIGNED NOT NULL, d DECIMAL(10, 2) NOT NULL, at DATETIME NOT NULL, raw BLOB NOT NULL, kind ENUM('a', 'b') NOT NULL, j JSON NOT NULL, t TIME NOT NULL, y YEAR NOT NULL, bits BIT(3) NOT NULL);";
    let sqlite = "CREATE TABLE t (flag BOOLEAN NOT NULL, big BIGINT NOT NULL, d DECIMAL(10, 2) NOT NULL, at DATETIME NOT NULL, raw BLOB NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('a', 'b')), j JSON NOT NULL, x, y YEAR NOT NULL, bits BIT NOT NULL);";
    let cases = [
        (
            "mysql",
            mysql,
            "SELECT flag, big, d, at, raw, kind, j, t, JSON_OBJECT('n', 1) AS o, y, bits FROM t",
            [
                "number",
                "number",
                "string",
                "Date",
                "Buffer",
                "'a' | 'b'",
                "unknown",
                "string",
                "{ n: number }",
                "number",
                "Buffer",
            ]
            .as_slice(),
        ),
        (
            "sqlite",
            sqlite,
            "SELECT flag, big, d, at, raw, kind, j, x, json_object('n', 1) AS o, y, bits FROM t",
            [
                "number",
                "number",
                "number",
                "string",
                "Buffer",
                "'a' | 'b'",
                "string",
                "unknown | null",
                "string",
                "number",
                "string",
            ]
            .as_slice(),
        ),
        (
            "mariadb",
            "CREATE TABLE t (flag TINYINT(1) NOT NULL, big BIGINT UNSIGNED NOT NULL, d DECIMAL(10, 2) NOT NULL, at DATETIME NOT NULL, bits BIT(3) NOT NULL, j JSON NOT NULL, u UUID NOT NULL, ip INET6 NOT NULL);",
            "SELECT flag, big, d, at, bits, j, u, ip FROM t",
            [
                "number", "number", "string", "Date", "Buffer", "unknown", "string", "string",
            ]
            .as_slice(),
        ),
        (
            "cockroachdb",
            "CREATE TABLE t (n INT NOT NULL, small INT4 NOT NULL, name STRING NOT NULL, doc JSONB NOT NULL, at TIMESTAMPTZ NOT NULL, u UUID NOT NULL);",
            "SELECT n, small, name, doc, at, u FROM t",
            ["string", "number", "string", "unknown", "Date", "string"].as_slice(),
        ),
    ];
    for (dialect, schema, sql, expected) in cases {
        let request = json!({"op": "query", "sql": sql, "schema": schema, "dialect": dialect, "typescript": {}});
        let answer = ask(&request);
        let found: Vec<_> = answer["columns"]
            .as_array()
            .expect("columns")
            .iter()
            .map(|column| column["type"].clone())
            .collect();
        assert_eq!(found, expected, "{dialect}");
    }
}

#[test]
fn query_rejects_a_typescript_driver_of_another_dialect() {
    let cases = [
        (
            "mysql",
            "pg",
            "driver \"pg\" does not fit dialect \"mysql\"; use \"mysql2\"",
        ),
        (
            "postgres",
            "better-sqlite3",
            "driver \"better-sqlite3\" does not fit dialect \"postgres\"; use \"postgres\"",
        ),
        (
            "postgres",
            "slonik",
            "driver \"slonik\" is not one of: better-sqlite3, mysql2, pg, postgres",
        ),
        (
            "mariadb",
            "pg",
            "driver \"pg\" does not fit dialect \"mariadb\"; use \"mysql2\"",
        ),
        (
            "cockroachdb",
            "mysql2",
            "driver \"mysql2\" does not fit dialect \"cockroachdb\"; use \"postgres\"",
        ),
    ];
    for (dialect, driver, error) in cases {
        let request = json!({"op": "query", "sql": "SELECT 1", "dialect": dialect, "typescript": {"driver": driver}});
        assert_eq!(ask(&request), json!({"error": error}));
    }
}

#[test]
fn query_answers_json_the_query_builds_as_its_typescript_type() {
    let sql = "SELECT json_build_object('id', id, 'two words', ARRAY[email], 'none', NULL) AS j, \
               jsonb_object_agg(name, email) AS m, '{}'::json AS o, json_agg(email) AS e FROM users GROUP BY id";
    let typed = |types: Value| {
        let request =
            json!({"op": "query", "sql": sql, "schema": SCHEMA, "typescript": {"types": types}});
        let answer = ask(&request);
        let columns = answer["columns"].as_array().expect("columns").clone();
        columns
            .into_iter()
            .map(|column| column["type"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        typed(json!({})),
        [
            json!("{ id: number; \"two words\": string[]; none: unknown }"),
            json!("Record<string, string | null>"),
            json!("Record<string, never>"),
            json!("(string | null)[]"),
        ]
    );
    assert_eq!(typed(json!({"JSON": "Doc"}))[0], json!("Doc"));
    let request = json!({"op": "query", "sql": "SELECT ARRAY[email] AS a FROM users", "schema": SCHEMA, "typescript": {"types": {"TEXT": "Email"}}});
    assert_eq!(ask(&request)["columns"][0]["type"], "Email[]");
}

#[test]
fn query_answers_enum_labels_inside_json_as_typescript_literals() {
    let schema = "CREATE TYPE species AS ENUM ('dog', 'cat', 'it''s'); \
                  CREATE TABLE pet (species species NOT NULL, legs INT CHECK (legs IN (2, 4)), \
                  kind TEXT CHECK (kind IN ('a', 'b')));";
    let sql = "SELECT to_json(pet) AS pet, json_agg(legs) AS legs, \
               json_build_object('kind', kind) AS kind FROM pet GROUP BY pet.*, kind";
    let request = json!({"op": "query", "sql": sql, "schema": schema, "typescript": {"types": {}}});
    let answer = ask(&request);
    let typed: Vec<Value> = answer["columns"]
        .as_array()
        .expect("columns")
        .iter()
        .map(|column| column["type"].clone())
        .collect();
    assert_eq!(
        typed,
        [
            json!(
                "{ species: 'dog' | 'cat' | \"it's\"; legs: 2 | 4 | null; kind: 'a' | 'b' | null }"
            ),
            json!("(2 | 4 | null)[]"),
            json!("{ kind: 'a' | 'b' | null }"),
        ]
    );
    assert_eq!(
        answer["columns"][2]["json"]["object"][0]["value"]["shape"],
        json!({"strings": ["a", "b"]})
    );
}

#[test]
fn query_answers_the_typescript_type_set_for_a_column_wherever_it_is_read() {
    let schema =
        "CREATE TABLE person (id BIGINT PRIMARY KEY, address JSONB, profile JSONB NOT NULL);";
    let types = json!({"person.address": "Address", "public.person.profile": "Profile", "BIGINT": "bigint"});
    let cases = [
        ("SELECT id, address, profile FROM person", ["bigint", "Address | null", "Profile"]),
        ("SELECT p.address AS a, p.profile, p.id FROM person p", ["Address | null", "Profile", "bigint"]),
        ("SELECT * FROM (SELECT address, profile, id FROM person) s", ["Address | null", "Profile", "bigint"]),
        (
            "WITH c AS (SELECT address, profile, id FROM person) SELECT address, profile, id FROM c",
            ["Address | null", "Profile", "bigint"],
        ),
        (
            "SELECT address->'street', jsonb_build_object('a', address), id::TEXT FROM person",
            ["unknown | null", "{ a: unknown }", "string"],
        ),
    ];
    for (sql, expected) in cases {
        let request =
            json!({"op": "query", "sql": sql, "schema": schema, "typescript": {"types": types}});
        let answer = ask(&request);
        let typed: Vec<&Value> = answer["columns"]
            .as_array()
            .expect("columns")
            .iter()
            .map(|column| &column["type"])
            .collect();
        assert_eq!(
            typed,
            expected.map(|ts| json!(ts)).iter().collect::<Vec<_>>(),
            "{sql}"
        );
    }
    let request = json!({"op": "query", "sql": "SELECT 1 FROM person WHERE id = $1 AND profile = $2", "schema": schema, "typescript": {"types": types}});
    let params = &ask(&request)["params"];
    assert_eq!(
        [&params[0]["type"], &params[1]["type"]],
        ["bigint", "unknown"]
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
            [text("{a}"), text("[1:1] = {1}"), text("[1]")],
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

#[test]
fn unknown_type_names_the_types_of_the_language_checked() {
    let schema = "CREATE TYPE r AS RANGE (subtype = int4); CREATE TABLE t (p r);";
    let message = |asked: Value| {
        let mut request = json!({"op": "query", "sql": "SELECT p FROM t", "schema": schema});
        request
            .as_object_mut()
            .expect("object")
            .extend(asked.as_object().expect("object").clone());
        ask(&request)["diagnostics"][0]["message"].clone()
    };
    assert_eq!(
        message(json!({})),
        "column `t.p` has type `R`, which has no Python type"
    );
    assert_eq!(
        message(json!({"typescript": {}})),
        "column `t.p` has type `R`, which has no TypeScript type"
    );
    assert_eq!(
        message(json!({"language": "go"})),
        "column `t.p` has type `R`, which has no Go type"
    );
}

#[test]
fn a_composite_is_a_tuple_in_python_text_in_typescript_and_has_no_go_type() {
    let schema = "CREATE TYPE address AS (city TEXT); CREATE TABLE t (p address);";
    let answer = |asked: Value| {
        let mut request = json!({"op": "query", "sql": "SELECT p FROM t", "schema": schema});
        request
            .as_object_mut()
            .expect("object")
            .extend(asked.as_object().expect("object").clone());
        ask(&request)
    };
    let python = answer(json!({}));
    assert_eq!(python["diagnostics"], json!([]));
    assert_eq!(python["columns"][0]["type"], "tuple[str | None]");
    let typescript = answer(json!({"typescript": {}}));
    assert_eq!(typescript["diagnostics"], json!([]));
    assert_eq!(typescript["columns"][0]["type"], "string | null");
    let arrays = "CREATE SCHEMA geo; CREATE TYPE geo.address AS (city TEXT); \
        CREATE TABLE t (p geo.address[]);";
    for (driver, typed) in [("pg", "string | null"), ("postgres", "string[] | null")] {
        let request = json!({"op": "query", "sql": "SELECT p FROM t", "schema": arrays, "typescript": {"driver": driver}});
        let answer = ask(&request);
        assert_eq!(answer["diagnostics"], json!([]), "{driver}");
        assert_eq!(answer["columns"][0]["type"], typed, "{driver}");
    }
    let plain = "CREATE TYPE address AS (city TEXT); CREATE TABLE t (p address[]);";
    let go =
        ask(&json!({"op": "query", "sql": "SELECT p FROM t", "schema": plain, "language": "go"}));
    assert_eq!(go["diagnostics"], json!([]));
    assert_eq!(
        go["columns"][0]["fields"],
        json!([{"name": "city", "sql_type": "TEXT", "nullable": true, "types": ["string", "[]byte"], "type": "*string"}])
    );
}

#[test]
fn a_composite_column_lists_its_fields_for_go() {
    let schema = "CREATE DOMAIN zip AS INT CHECK (VALUE > 0); \
        CREATE DOMAIN street AS TEXT NOT NULL; \
        CREATE TYPE address AS (city TEXT, code zip, line street); \
        CREATE TYPE person AS (name TEXT, homes address[]); \
        CREATE TABLE t (id INT, who person);";
    let answer = |language: &str| {
        ask(
            &json!({"op": "query", "sql": "SELECT id, who FROM t", "schema": schema, "language": language}),
        )
    };
    let go = answer("go");
    assert_eq!(go["columns"][0].get("fields"), None);
    let who = &go["columns"][1]["fields"];
    assert_eq!(who[0]["name"], "name");
    assert_eq!(who[1]["sql_type"], "ARRAY<ADDRESS>");
    assert_eq!(
        who[1]["fields"],
        json!([
            {"name": "city", "sql_type": "TEXT", "nullable": true, "types": ["string", "[]byte"], "type": "*string"},
            {"name": "code", "sql_type": "INT", "nullable": true, "types": ["int32", "int64", "int"], "type": "*int32"},
            {"name": "line", "sql_type": "TEXT", "nullable": false, "types": ["string", "[]byte"], "type": "string"},
        ])
    );
    assert_eq!(answer("python")["columns"][1].get("fields"), None);
}

#[test]
fn unknown_type_keeps_a_column_named_like_the_language() {
    let schema = "CREATE TYPE r AS RANGE (subtype = int4); CREATE TABLE t (\"Python type\" r);";
    let sql = "SELECT \"Python type\" FROM t";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema": schema, "language": "go"}));
    assert_eq!(
        answer["diagnostics"][0]["message"],
        "column `t.Python type` has type `R`, which has no Go type"
    );
}

#[test]
fn an_integer_literal_has_the_type_the_server_gives_it() {
    let sql = "SELECT 1 AS a, 3000000000 AS b, sum(3000000000) AS c";
    let types = |language: &str| -> Vec<Value> {
        let answer = ask(&json!({"op": "query", "sql": sql, "language": language}));
        let columns = answer["columns"].as_array().expect("columns");
        columns.iter().map(|c| c["type"].clone()).collect()
    };
    assert_eq!(types("go"), ["int32", "int64", "pgtype.Numeric"]);
    assert_eq!(types("python"), ["int", "int", "decimal.Decimal"]);
}

#[test]
fn a_literal_without_a_sql_type_keeps_its_typescript_type() {
    let sql = "SELECT 1 AS a, CASE WHEN id > 1 THEN 1 ELSE 2 END AS b, 'x' AS c FROM users";
    let answer = ask(
        &json!({"op": "query", "sql": sql, "schema": SCHEMA, "dialect": "mysql", "typescript": {}}),
    );
    let columns = answer["columns"].as_array().expect("columns");
    let types: Vec<_> = columns.iter().map(|c| c["type"].clone()).collect();
    assert_eq!(types, ["number", "number", "'x'"]);
}

#[test]
fn go_types_are_those_the_driver_of_the_dialect_uses() {
    let schema = "CREATE TYPE feeling AS ENUM ('ok'); CREATE TABLE t (id BIGINT NOT NULL, name TEXT, price DECIMAL, at POINT, \
        mood feeling, tags TEXT[], ok BOOLEAN NOT NULL);";
    let go = |dialect: &str, sql: &str| {
        ask(
            &json!({"op": "query", "sql": sql, "schema": schema, "dialect": dialect, "language": "go"}),
        )
    };
    let pg = go(
        "postgres",
        "SELECT id, name, price, at, tags FROM t WHERE id = $1",
    );
    let fields: Vec<&Value> = pg["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["type"])
        .collect();
    assert_eq!(
        fields,
        [
            &json!("int64"),
            &json!("*string"),
            &json!("pgtype.Numeric"),
            &Value::Null,
            &json!("*[]string")
        ]
    );
    assert_eq!(pg["columns"][0]["types"], json!(["int64", "int"]));
    assert_eq!(pg["params"][0]["types"], json!(["int64", "int"]));
    assert_eq!(pg["params"][0]["placeholder"], "$1");
    assert_eq!(pg["database"], "PostgreSQL");
    assert_eq!(
        go("postgres", "SELECT mood FROM t")["columns"][0]["types"],
        json!(["string", "[]byte"])
    );
    let sqlite = go("sqlite", "SELECT ok FROM t WHERE ok = ?");
    assert_eq!(sqlite["columns"][0]["types"], json!(["bool"]));
    assert_eq!(
        sqlite["params"][0]["types"],
        json!(["bool", "int64", "int"])
    );
    assert_eq!(sqlite["params"][0]["placeholder"], "1");
    assert_eq!(sqlite["database"], "SQLite");
    let mysql = ask(
        &json!({"op": "query", "sql": "SELECT n, ok FROM m", "dialect": "mysql", "language": "go",
        "schema": "CREATE TABLE m (n TINYINT, ok BOOLEAN NOT NULL);"}),
    );
    assert_eq!(
        mysql["columns"][0]["types"],
        json!(["int8", "int16", "int32", "int64", "int"])
    );
    assert_eq!(
        mysql["columns"][1]["types"],
        json!(["bool", "int8", "int16", "int32", "int64", "int"])
    );
    assert_eq!(mysql["database"], "MySQL");
    assert_eq!(go("duckdb", "SELECT 1")["database"], "duckdb");
    let mariadb = go("mariadb", "SELECT ok FROM t WHERE ok = ?");
    assert_eq!(mariadb["database"], "MariaDB");
    assert_eq!(mariadb["params"][0]["placeholder"], "1");
    let cockroachdb = go("cockroachdb", "SELECT price FROM t WHERE id = $1");
    assert_eq!(cockroachdb["database"], "CockroachDB");
    assert_eq!(cockroachdb["params"][0]["placeholder"], "$1");
    assert_eq!(
        cockroachdb["columns"][0]["types"],
        json!(["pgtype.Numeric", "float64", "string"])
    );
    assert_eq!(
        ask(&json!({"op": "query", "sql": "SELECT 1"})).get("database"),
        None
    );
}

#[test]
fn mariadb_types_are_text_and_bytes_in_go_and_typescript() {
    let types = |asked: Value| -> Vec<Value> {
        let mut request = json!({"op": "query", "sql": "SELECT u, a, b, v FROM t", "dialect": "mariadb",
            "schema": "CREATE TABLE t (u UUID NOT NULL, a INET4 NOT NULL, b INET6 NOT NULL, v VECTOR(3) NOT NULL);"});
        for (key, value) in asked.as_object().expect("an object") {
            request[key] = value.clone();
        }
        ask(&request)["columns"]
            .as_array()
            .expect("columns")
            .iter()
            .map(|column| column["type"].clone())
            .collect()
    };
    assert_eq!(
        types(json!({"language": "go"})),
        ["string", "string", "string", "[]byte"]
    );
    assert_eq!(
        types(json!({"typescript": {}})),
        ["string", "string", "string", "Buffer"]
    );
}

#[test]
fn go_types_follow_the_kind_of_each_sql_type() {
    let types = |dialect: &str, schema: &str| -> Vec<String> {
        let found = ask(
            &json!({"op": "query", "sql": "SELECT * FROM k", "schema": schema, "dialect": dialect, "language": "go"}),
        );
        found["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|column| {
                let types: Vec<&str> = column["types"].as_array().map_or(vec!["-"], |types| {
                    types.iter().filter_map(Value::as_str).collect()
                });
                format!(
                    "{}: {}",
                    column["sql_type"].as_str().unwrap(),
                    types.join(" ")
                )
            })
            .collect()
    };
    assert_eq!(
        types(
            "postgres",
            "CREATE TABLE k (a BOOLEAN, b SMALLINT, c INT, d BIGINT, e REAL, f DOUBLE PRECISION, g NUMERIC(10,2), \
            h TEXT, i BYTEA, j JSON, k DATE, l TIME, m TIMESTAMPTZ, n UUID, o INTERVAL, p INET, q MACADDR, r OID, s BIT(3))"
        ),
        [
            "BOOLEAN: bool",
            "SMALLINT: int16 int32 int64 int",
            "INT: int32 int64 int",
            "BIGINT: int64 int",
            "FLOAT: float32 float64",
            "DOUBLE: float64",
            "DECIMAL(10, 2): pgtype.Numeric float64 string",
            "TEXT: string []byte",
            "VARBINARY: []byte",
            "JSON: -",
            "DATE: time.Time",
            "TIME: -",
            "TIMESTAMPTZ: time.Time",
            "UUID: pgtype.UUID uuid.UUID [16]byte string",
            "INTERVAL: pgtype.Interval time.Duration",
            "INET: netip.Prefix netip.Addr net.IPNet net.IP",
            "MACADDR: net.HardwareAddr",
            "OID: uint32",
            "BIT(3): -",
        ]
    );
    assert_eq!(
        types(
            "mysql",
            "CREATE TABLE k (a TINYINT(1), b BOOLEAN, c TINYINT, d MEDIUMINT, e INT UNSIGNED, f TINYINT UNSIGNED, \
            g MEDIUMINT UNSIGNED, h BIGINT UNSIGNED, i FLOAT, j DOUBLE, k DECIMAL(5,2), l VARCHAR(5), m JSON, n BLOB, \
            o BIT(3), p DATE, q DATETIME, r TIME, s TIMESTAMP, t YEAR, u ENUM('a'), v SMALLINT UNSIGNED)"
        ),
        [
            "TINYINT(1): bool int8 int16 int32 int64 int",
            "BOOLEAN: bool int8 int16 int32 int64 int",
            "TINYINT: int8 int16 int32 int64 int",
            "MEDIUMINT: int32 int64 int",
            "UINT: uint32 uint64 uint int64 int",
            "UTINYINT: byte uint16 uint32 uint64 uint int16 int32 int64 int",
            "UMEDIUMINT: uint32 uint64 uint int32 int64 int",
            "UBIGINT: uint64 uint",
            "FLOAT: float32 float64",
            "DOUBLE: float64",
            "DECIMAL(5, 2): string []byte float64",
            "VARCHAR(5): string []byte",
            "JSON: []byte string",
            "BLOB: []byte string",
            "BIT(3): []byte string",
            "DATE: time.Time string []byte",
            "DATETIME: time.Time string []byte",
            "TIME: string []byte",
            "TIMESTAMPTZ: time.Time string []byte",
            "YEAR: int16 int32 int64 int",
            "ENUM('a'): string []byte",
            "USMALLINT: uint16 uint32 uint64 uint int32 int64 int",
        ]
    );
    assert_eq!(
        types(
            "sqlite",
            "CREATE TABLE k (a INTEGER, b BOOLEAN, c REAL, d DECIMAL, e TEXT, f BLOB, g JSON, h UUID, i DATE, j TIME, \
            k DATETIME)"
        ),
        [
            "INT: int64 int",
            "BOOLEAN: bool",
            "FLOAT: float64",
            "DECIMAL: float64 string",
            "TEXT: string []byte",
            "VARBINARY: []byte string",
            "JSON: string []byte",
            "UUID: string []byte",
            "DATE: time.Time string",
            "TIME: string",
            "DATETIME: time.Time string",
        ]
    );
    assert_eq!(
        types("duckdb", "CREATE TABLE k (a UTINYINT, b UBIGINT)"),
        [
            "UTINYINT: byte uint16 uint32 uint64 uint int16 int32 int64 int",
            "UBIGINT: uint64 uint",
        ]
    );
}

#[test]
fn typescript_types_follow_the_kind_of_each_sql_type() {
    let types = |driver: &str, dialect: &str, schema: &str| -> Vec<String> {
        let found = ask(
            &json!({"op": "query", "sql": "SELECT * FROM k", "schema": schema, "dialect": dialect, "typescript": {"driver": driver}}),
        );
        found["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|column| {
                format!(
                    "{}: {}",
                    column["sql_type"].as_str().unwrap(),
                    column["type"].as_str().unwrap()
                )
            })
            .collect()
    };
    let postgres = "CREATE TABLE k (a SMALLINT NOT NULL, b BIGINT NOT NULL, c OID NOT NULL, d REAL NOT NULL, \
        e BOOLEAN NOT NULL, f TIMESTAMPTZ NOT NULL, g BYTEA NOT NULL, h JSONB NOT NULL, i INTERVAL NOT NULL, j POINT NOT NULL)";
    assert_eq!(
        types("pg", "postgres", postgres),
        [
            "SMALLINT: number",
            "BIGINT: string",
            "OID: number",
            "FLOAT: number",
            "BOOLEAN: boolean",
            "TIMESTAMPTZ: Date",
            "VARBINARY: Buffer",
            "JSONB: unknown",
            "INTERVAL: import(\"postgres-interval\").IPostgresInterval",
            "POINT: string",
        ]
    );
    assert_eq!(
        types("postgres", "postgres", postgres)[8..],
        ["INTERVAL: string", "POINT: string"]
    );
    assert_eq!(
        types(
            "pg",
            "duckdb",
            "CREATE TABLE k (a TINYINT NOT NULL, b UTINYINT NOT NULL, c DATETIME NOT NULL, d INT[3] NOT NULL)"
        ),
        ["TINYINT: number", "UTINYINT: number", "DATETIME: Date", "ARRAY<INT>[3]: number[]"]
    );
    assert_eq!(
        types(
            "mysql2",
            "mysql",
            "CREATE TABLE k (a TINYINT(1) NOT NULL, b INT UNSIGNED NOT NULL, c DOUBLE NOT NULL, d DATETIME NOT NULL, \
            e BIT(3) NOT NULL, f GEOMETRY NOT NULL, g DECIMAL(5,2) NOT NULL, h DOUBLE UNSIGNED NOT NULL)"
        ),
        [
            "TINYINT(1): number",
            "UINT: number",
            "DOUBLE: number",
            "DATETIME: Date",
            "BIT(3): Buffer",
            "GEOMETRY: unknown",
            "DECIMAL(5, 2): string",
            "UDOUBLE: number",
        ]
    );
    assert_eq!(
        types(
            "better-sqlite3",
            "sqlite",
            "CREATE TABLE k (a INTEGER NOT NULL, b JSON NOT NULL, c BLOB NOT NULL, d JSONB NOT NULL, e PHOTOBLOB NOT NULL)"
        ),
        ["INT: number", "JSON: string", "VARBINARY: Buffer", "JSONB: Buffer", "PHOTOBLOB: Buffer"]
    );
}

#[test]
fn a_go_column_or_parameter_answers_the_types_entry_it_is_configured_by() {
    let config = "[types]\nuuid = \"github.com/google/uuid.UUID\"\nBOOLEAN = \"int\"\n\
        \"users.id\" = \"example.com/app.UserID\"\n\"users.n\" = \"int\"";
    let schema =
        "CREATE TABLE users (id BIGINT PRIMARY KEY, token UUID NOT NULL, n INT NOT NULL, m INT);";
    let sql = "SELECT id, token, m FROM users WHERE token = $1 AND $2";
    let answer = |language: &str| {
        ask(
            &json!({"op": "query", "sql": sql, "schema": schema, "config": config, "language": language}),
        )
    };
    let go = answer("go");
    let configured = |kind: &str| -> Vec<Value> {
        go[kind]
            .as_array()
            .expect("a list")
            .iter()
            .map(|item| item["configured"].clone())
            .collect()
    };
    assert_eq!(
        configured("columns"),
        [
            json!("example.com/app.UserID"),
            json!("github.com/google/uuid.UUID"),
            Value::Null
        ]
    );
    assert_eq!(
        configured("params"),
        [json!("github.com/google/uuid.UUID"), json!("int")]
    );
    assert_eq!(answer("python")["columns"][0].get("configured"), None);
}

#[test]
fn every_typescript_and_go_value_entry_types_a_column() {
    let cases = [
        (
            "typescript.pg.reads",
            "postgres",
            json!({"typescript": {"driver": "pg"}}),
            "SELECT CAST('1 day' AS INTERVAL) AS v",
            json!("import(\"postgres-interval\").IPostgresInterval"),
        ),
        (
            "typescript.postgres.reads",
            "postgres",
            json!({"typescript": {}}),
            "SELECT true AS v",
            json!("boolean"),
        ),
        (
            "typescript.mysql2.reads",
            "mysql",
            json!({"typescript": {}}),
            "SELECT CAST('2024-01-02' AS DATE) AS v",
            json!("Date | null"),
        ),
        (
            "typescript.better-sqlite3.reads",
            "sqlite",
            json!({"typescript": {}}),
            "SELECT json_object('a', 1) AS v",
            json!("string"),
        ),
        (
            "go.pgx.scans",
            "postgres",
            json!({"language": "go"}),
            "SELECT CAST(1 AS SMALLINT) AS v",
            json!(["int16", "int32", "int64", "int"]),
        ),
        (
            "go.mysql.scans",
            "mysql",
            json!({"language": "go"}),
            "SELECT CAST('2024-01-02' AS DATE) AS v",
            json!(["time.Time", "string", "[]byte"]),
        ),
        (
            "go.sqlite3.scans",
            "sqlite",
            json!({"language": "go"}),
            "SELECT CAST(1 AS INTEGER) AS v",
            json!(["int64", "int"]),
        ),
    ];
    for (entry, dialect, asked, sql, expected) in cases {
        let mut request = json!({"op": "query", "sql": sql, "dialect": dialect});
        for (key, value) in asked.as_object().into_iter().flatten() {
            request[key] = value.clone();
        }
        let column = &ask(&request)["columns"][0];
        let found = if expected.is_array() {
            &column["types"]
        } else {
            &column["type"]
        };
        assert_eq!(found, &expected, "{entry}");
    }
}

#[test]
fn query_does_not_replay_a_down_section_of_a_joined_schema() {
    let schema = [
        "-- +goose Up\nCREATE TABLE users (id INTEGER);\n-- +goose Down\nDROP TABLE users;",
        "-- +goose Up\nALTER TABLE users ADD nick TEXT;\n-- +goose Down\nALTER TABLE users DROP nick;",
    ]
    .join(";\n");
    let sql = "SELECT nick FROM users";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema": schema}));
    assert_eq!(answer["diagnostics"], json!([]));
}

#[test]
fn query_reads_each_schema_file_by_its_own_markers() {
    let schema = [
        "-- +goose Up\nCREATE TABLE users (id INTEGER);\n-- +goose Down\nDROP TABLE users;",
        "ALTER TABLE users ADD nick TEXT;",
        "-- +goose Down\nALTER TABLE users ADD bio TEXT;",
    ];
    let sql = "SELECT nick, bio FROM users";
    let answer = ask(&json!({"op": "query", "sql": sql, "schema": schema}));
    assert_eq!(answer["diagnostics"], json!([]));
}

#[test]
fn an_override_beside_its_own_sql_type_keeps_the_type_of_both() {
    let schema = "CREATE TABLE t (mode TEXT NOT NULL, name TEXT NOT NULL);";
    let types = json!({"t.mode": "typing.Literal[\"r\", \"w\"]"});
    for sql in [
        "SELECT COALESCE(mode, name) AS x FROM t",
        "SELECT mode AS x FROM t UNION SELECT name FROM t",
    ] {
        for host in [
            json!({"language": "go"}),
            json!({"typescript": {"driver": "better-sqlite3"}}),
        ] {
            let mut request = json!({"op": "query", "sql": sql, "schema": schema, "dialect": "sqlite", "settings": {"types": types}});
            request
                .as_object_mut()
                .expect("object")
                .extend(host.as_object().expect("object").clone());
            let answer = ask(&request);
            let column = &answer["columns"][0];
            assert_eq!(column["sql_type"], "TEXT", "{sql}: {answer}");
            assert_eq!(column["type"], "string", "{sql}: {answer}");
        }
    }
}
