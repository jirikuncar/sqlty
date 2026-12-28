//! Tagged templates: the `compose` op, and `query` checking one as the ESLint plugin asks.

#![expect(clippy::expect_used, reason = "a bad answer fails the test")]

use serde_json::{json, Value};
use sqlty_wasm::run;

const SCHEMA: &str = "CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL, email TEXT); \
    CREATE TABLE t (d DATE, b BOOLEAN, j JSON, n BIGINT, s TEXT, p NUMERIC(10, 2)); \
    CREATE TABLE payments (kind TEXT NOT NULL, card TEXT, iban TEXT, \
    CHECK ((kind IN ('visa', 'amex') AND card IS NOT NULL AND iban IS NULL) \
    OR (kind = 'iban' AND iban IS NOT NULL AND card IS NULL))); \
    CREATE TABLE tags (kind TEXT NOT NULL, label TEXT, \
    CHECK ((kind = 'a' AND label IS NOT NULL) OR (kind = 'b' AND label IS NOT NULL)));";

fn ask(request: &Value) -> Value {
    serde_json::from_str(&run(&request.to_string())).expect("JSON")
}

fn compose(template: &Value, more: &Value) -> Value {
    let mut request = json!({"op": "compose", "template": template});
    for (key, value) in more.as_object().expect("object") {
        request[key] = value.clone();
    }
    ask(&request)
}

fn check(sql: &str, template: &Value, more: &Value) -> Value {
    let mut template = template.clone();
    if template.get("quasis").is_none() {
        template["quasis"] = json!([{"raw": sql, "start": 3}]);
    }
    template["tag"] = json!({"start": 0, "end": 3});
    let mut request =
        json!({"op": "query", "schema": SCHEMA, "typescript": {}, "template": template});
    for (key, value) in more.as_object().expect("object") {
        request[key] = value.clone();
    }
    ask(&request)
}

#[test]
fn interpolations_become_placeholders_mapped_back_to_the_source() {
    let template = json!({
        "quasis": [{"raw": "SELECT ", "start": 10}, {"raw": " AS x", "start": 30}],
        "expressions": [{"start": 19, "end": 28}],
    });
    let ranges = json!([[7, 9], [10, 12], [0, 0]]);
    let found = compose(&template, &json!({"ranges": ranges}));
    assert_eq!(found["sql"], "SELECT $1 AS x");
    assert_eq!(found["ranges"], json!([[19, 28], [31, 33], [10, 11]]));
    let at: Vec<Value> = [5, 10, 17, 19, 30, 35, 36]
        .iter()
        .map(|&at| compose(&template, &json!({"at": at}))["at"].clone())
        .collect();
    assert_eq!(
        at,
        [
            Value::Null,
            json!(0),
            json!(7),
            Value::Null,
            json!(9),
            json!(14),
            Value::Null
        ]
    );
    assert_eq!(
        compose(&template, &json!({"dialect": "mysql"}))["sql"],
        "SELECT ? AS x"
    );
    let spliced =
        json!({"quasis": [{"pieces": [{"raw": "a", "start": 0}, {"raw": "b", "start": 5}]}]});
    assert_eq!(
        compose(&spliced, &json!({"ranges": [[1, 2]]}))["ranges"],
        json!([[5, 6]])
    );
    assert_eq!(
        compose(&json!({"quasis": []}), &json!({"ranges": [[0, 0]]}))["ranges"],
        json!([[0, 1]])
    );
    assert_eq!(
        ask(&json!({"op": "compose"}))["error"],
        "compose needs a template"
    );
}

#[test]
fn escapes_and_line_continuations_are_cooked_and_mapped_back() {
    let raw = "a\\n\\x41\\u0042\\u{1F600}\\`\\\nb";
    let template = json!({"quasis": [{"raw": raw, "start": 0}]});
    let found = compose(&template, &json!({"at": 13, "ranges": [[5, 6], [3, 4]]}));
    assert_eq!(found["sql"], "a\nAB\u{1F600}`b");
    assert_eq!(found["at"], 4);
    assert_eq!(found["ranges"], json!([[13, 22], [7, 13]]));
    let cooked = |raw: &str| {
        compose(&json!({"quasis": [{"raw": raw, "start": 0}]}), &json!({}))["sql"].clone()
    };
    assert_eq!(
        cooked("\\t\\r\\b\\f\\v\\0\\q\\\r\nx\\\u{2028}y"),
        "\t\r\u{8}\u{c}\u{b}\0qxy"
    );
    assert_eq!(cooked("\\u{}\\uZZ\\x4"), "u{}uZZx4");
    assert_eq!(cooked("\\u{110000}"), "\u{FFFD}");
    assert_eq!(cooked("end\\"), "end\\");
    assert_eq!(cooked("\\uD83D\\uDE00"), "\u{1F600}");
}

#[test]
fn row_types_follow_transform_and_field_transform() {
    let typed = |sql: &str, target: Value| {
        check(sql, &json!({"target": target}), &json!({}))["type"].clone()
    };
    let sql = "SELECT id AS user_id, email AS total, name AS \"two words\" FROM users";
    assert_eq!(
        typed(
            sql,
            json!({"transform": "{type}[]", "fieldTransform": "camel"})
        ),
        "{ userId: number; total: string | null; \"two words\": string }[]"
    );
    assert_eq!(
        typed(
            "SELECT id AS user_id FROM users",
            json!({"fieldTransform": "pascal"})
        ),
        "{ UserId: number }"
    );
    assert_eq!(
        typed(
            "SELECT id AS \"userId\" FROM users",
            json!({"fieldTransform": "screaming snake"})
        ),
        "{ USER_ID: number }"
    );
    assert_eq!(
        typed(
            "SELECT id AS \"aB2c\" FROM users",
            json!({"fieldTransform": "snake"})
        ),
        "{ a_b2c: number }"
    );
    assert_eq!(
        typed(
            "SELECT id AS a__b_, id AS \"_x\" FROM users",
            json!({"fieldTransform": "camel"})
        ),
        "{ aB_: number; X: number }"
    );
    assert_eq!(
        typed(
            "SELECT id AS \"\" FROM users",
            json!({"fieldTransform": "pascal"})
        ),
        "{ \"\": number }"
    );
    assert_eq!(typed("SELECT", json!({})), "Record<string, never>");
    assert_eq!(typed("SELECT id, id FROM users", json!({})), Value::Null);
}

#[test]
fn a_missing_or_stale_row_type_is_reported_with_its_fix() {
    let problems = |written: Value| {
        check(
            "SELECT id FROM users",
            &json!({"type_arguments": written}),
            &json!({}),
        )["problems"]
            .clone()
    };
    assert_eq!(
        problems(Value::Null),
        json!([{"rule": "stale-rewrite", "message": "Query is missing its row type: { id: number }", "severity": "warn", "autofix": true,
            "start": 0, "end": 3, "fix": [{"start": 3, "end": 3, "replacement": "<{ id: number }>", "title": "Annotate the row type { id: number }"}]}])
    );
    assert_eq!(
        problems(json!({"start": 3, "end": 20, "inner": "{ id : number ; }"})),
        json!([])
    );
    assert_eq!(problems(json!({"start": 3, "end": 20})), json!([]));
    assert_eq!(
        problems(json!({"start": 3, "end": 20, "inner": "{ id: string }"})),
        json!([{"rule": "column-type-mismatch", "message": "column `id` is number, but `id` in the row type is string", "severity": "error", "autofix": true,
            "start": 3, "end": 20, "fix": [{"start": 3, "end": 20, "replacement": "<{ id: number }>", "title": "Annotate the row type { id: number }"}]}])
    );
    let quoted = check(
        "SELECT id AS \"a b\" FROM users",
        &json!({"type_arguments": {"start": 3, "end": 9, "inner": "{ 'a b': number, 'c\"': x }"}}),
        &json!({}),
    );
    assert_eq!(
        quoted["problems"][0]["message"],
        "`c\"` in the row type matches no column of the query"
    );
    let same = check(
        "SELECT id AS \"a b\" FROM users",
        &json!({"type_arguments": {"start": 3, "end": 9, "inner": "{ 'a b': number }"}}),
        &json!({}),
    );
    assert_eq!(same["problems"], json!([]));
    let skipped = check(
        "SELECT id FROM users",
        &json!({"target": {"skipTypeAnnotations": true}}),
        &json!({}),
    );
    assert_eq!(
        (skipped["type"].clone(), skipped["problems"].clone()),
        (json!("{ id: number }"), json!([]))
    );
}

#[test]
fn each_key_of_a_row_type_is_judged_by_the_row_type_rules() {
    let sql = "SELECT id, email, name FROM users";
    let judged = |inner: &str, more: &Value| {
        let template = json!({"type_arguments": {"start": 3, "end": 9, "inner": inner}, "target": {"transform": "{type}[]"}});
        check(sql, &template, more)["problems"]
            .as_array()
            .expect("problems")
            .iter()
            .map(|p| json!([p["rule"], p["message"]]))
            .collect::<Vec<_>>()
    };
    let none = json!({});
    assert_eq!(
        judged(
            "{ readonly id: number, email: null | string, 'name': string }[]",
            &none
        ),
        Vec::<Value>::new()
    );
    assert_eq!(
        judged("{ id: string; email: string; nme: string }[]", &none),
        [
            json!(["column-type-mismatch", "column `id` is number, but `id` in the row type is string"]),
            json!(["nullable-mismatch", "column `email` can be NULL, but `email` in the row type is string: use string | null"]),
            json!(["column-name-mismatch", "column `name` has no key `name` in the row type"]),
            json!(["column-name-mismatch", "`nme` in the row type matches no column of the query"]),
        ]
    );
    assert_eq!(
        judged(
            "{ id: number; email?: string; name: string; 'f\\'': () => void; }[]",
            &none
        ),
        [
            json!(["nullable-mismatch", "column `email` can be NULL, but `email` in the row type is string | undefined: use string | null"]),
            json!(["column-name-mismatch", "`f\\'` in the row type matches no column of the query"]),
        ]
    );
    assert_eq!(
        judged(
            "{ id: number; email?: string | null; name: string }[]",
            &none
        ),
        Vec::<Value>::new()
    );
    let wrong = json!({"type_arguments": {"start": 3, "end": 9, "inner": "{ id: string; email: string; name: number }[]"}, "target": {"transform": "{type}[]"}});
    let fixes: Vec<usize> = check(sql, &wrong, &none)["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|p| p["fix"].as_array().map_or(0, Vec::len))
        .collect();
    assert_eq!(fixes, [1, 0, 0]);
    let redundant = "{ id: number | null; email: string | null; name: string }[]";
    assert_eq!(judged(redundant, &none), Vec::<Value>::new());
    assert_eq!(
        judged(
            redundant,
            &json!({"config": "[rules]\n\"redundant-optional\" = \"warn\"\n"})
        ),
        [json!([
            "redundant-optional",
            "column `id` is never NULL: `id` in the row type can be number"
        ])]
    );
    for unreadable in [
        "{ id: number }",
        "Array<{ id: number }>",
        "{ id }[]",
        "User[]",
    ] {
        assert_eq!(
            judged(unreadable, &none),
            [json!(["column-type-mismatch", "Row type does not match the query: expected { id: number; email: string | null; name: string }[]"])],
            "{unreadable}"
        );
    }
    let suggested = check(
        "SELECT id FROM users",
        &json!({"enforce": "suggest"}),
        &json!({}),
    );
    assert_eq!(suggested["problems"][0]["autofix"], false);
}

#[test]
fn variants_agree_on_a_row_type_or_leave_it_unjudged() {
    let variant = |sql: &str| json!({"quasis": [{"raw": sql, "start": 3}]});
    let checked = |variants: Value| {
        ask(
            &json!({"op": "query", "schema": SCHEMA, "typescript": {}, "template": {
                "variants": variants, "tag": {"start": 0, "end": 3}, "type_arguments": {"start": 3, "end": 9, "inner": "{ id: string }"},
            }}),
        )
    };
    let same = checked(json!([
        variant("SELECT id FROM users"),
        variant("SELECT id FROM users WHERE id = 1")
    ]));
    assert_eq!(
        (&same["type"], same["problems"].as_array().map(Vec::len)),
        (&json!("{ id: number }"), Some(1))
    );
    let differ = checked(json!([
        variant("SELECT id FROM users"),
        variant("SELECT name AS id FROM users")
    ]));
    assert_eq!(
        (differ.get("type"), &differ["problems"]),
        (None, &json!([]))
    );
    let unknown = checked(json!([
        variant("SELECT nme FROM users"),
        variant("SELECT nme FROM users")
    ]));
    assert_eq!(unknown["problems"].as_array().map(Vec::len), Some(1));
    assert_eq!(checked(json!([]))["problems"], json!([]));
    assert_eq!(compose(&json!({"variants": []}), &json!({}))["sql"], "");
    let failed = ask(
        &json!({"op": "query", "dialect": "nope", "template": {"variants": [variant("SELECT 1")]}}),
    );
    assert!(failed["error"].is_string());
}

#[test]
fn columns_that_share_a_key_are_reported_without_a_row_type() {
    let found = check(
        "SELECT name, name AS \"Name\" FROM users",
        &json!({"target": {"fieldTransform": "pascal"}}),
        &json!({}),
    );
    assert_eq!(found.get("type"), None);
    assert_eq!(
        found["problems"],
        json!([{"rule": "duplicate-column", "message": "Columns `name` and `Name` both become the key `Name`: alias one", "severity": "error",
            "autofix": false, "start": 0, "end": 3, "fix": []}])
    );
    let skipped = check(
        "SELECT name, name AS \"Name\" FROM users",
        &json!({"target": {"fieldTransform": "pascal", "skipTypeAnnotations": true}}),
        &json!({}),
    );
    assert_eq!(skipped["problems"], json!([]));
}

#[test]
fn a_row_type_on_a_statement_without_rows_is_removed() {
    let template = json!({"type_arguments": {"start": 3, "end": 9, "inner": "{}"}});
    let found = check("DELETE FROM users WHERE id = 1", &template, &json!({}));
    assert_eq!(
        found["problems"],
        json!([{"rule": "row-type-without-rows", "message": "the statement returns no rows: remove the row type", "severity": "error", "autofix": true,
            "start": 3, "end": 9, "fix": [{"start": 3, "end": 9, "replacement": "", "title": "Remove the row type"}]}])
    );
    let ignored = check(
        "DELETE FROM users WHERE id = 1",
        &template,
        &json!({"config": "[rules]\n\"row-type-without-rows\" = \"ignore\"\n"}),
    );
    assert_eq!(ignored["problems"], json!([]));
}

#[test]
fn sql_problems_point_at_the_source_and_unknown_sql_is_an_error() {
    let template = json!({
        "quasis": [{"raw": "SELECT nme FROM users WHERE id = ", "start": 3}, {"raw": "", "start": 40}],
        "expressions": [{"start": 38, "end": 39}],
        "type_arguments": {"start": 1, "end": 2},
    });
    let found = check("", &template, &json!({}));
    assert_eq!(found["sql"], "SELECT nme FROM users WHERE id = $1");
    assert_eq!(
        (
            &found["problems"][0]["rule"],
            &found["problems"][0]["start"],
            &found["problems"][0]["end"]
        ),
        (&json!("unknown-column"), &json!(10), &json!(13))
    );
    assert_eq!(
        found["problems"][0]["fix"][0],
        json!({"start": 10, "end": 13, "replacement": "name", "title": "Replace with `name`"})
    );
    assert_eq!(found.get("type"), None);
    let wrong = check(
        "SELECT 1",
        &json!({}),
        &json!({"typescript": {"driver": "mysql2"}}),
    );
    assert_eq!(
        wrong["error"],
        "driver \"mysql2\" does not fit dialect \"postgres\"; use \"postgres\""
    );
    assert!(check("SELECT 1", &json!({}), &json!({"dialect": "nope"}))["error"].is_string());
    let defaulted = ask(
        &json!({"op": "query", "schema": SCHEMA, "template": {"quasis": [{"raw": "SELECT id FROM users", "start": 0}]}}),
    );
    assert_eq!(defaulted["problems"][0]["rule"], "stale-rewrite");
}

fn judged(driver: &str, sql: &[&str], members: &Value) -> Vec<Value> {
    let quasis: Vec<Value> = sql
        .iter()
        .chain(&[""])
        .enumerate()
        .map(|(i, raw)| json!({"raw": raw, "start": 100 * i}))
        .collect();
    let expressions: Vec<Value> = members
        .as_array()
        .expect("array")
        .iter()
        .enumerate()
        .map(|(i, members)| json!({"start": 100 * i + 90, "end": 100 * i + 95, "members": members}))
        .collect();
    let template = json!({"quasis": quasis, "expressions": expressions, "target": {"skipTypeAnnotations": true}});
    let found = check("", &template, &json!({"typescript": {"driver": driver}}));
    found["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|p| json!([p["message"], p["start"]]))
        .collect()
}

#[test]
fn interpolated_values_are_judged_as_the_driver_sends_them() {
    let sql = [
        "SELECT 1 FROM t WHERE d = ",
        " AND b = ",
        " AND j = ",
        " AND n = ",
        " AND s = ",
    ];
    let found = judged(
        "postgres",
        &sql,
        &json!([
            [{"number": "1e+300"}],
            [{"boolean": true}, {"string": "nope"}],
            [{"date": true}, {"string": "x"}, {"number": "1"}, {"boolean": false}],
            [{"string": "forty"}, {"number": "4.5"}],
            [{"undefined": true}],
        ]),
    );
    assert_eq!(
        found,
        [
            json!([
                "parameter 1 is 1e+300, which postgres.js cannot read as a date",
                90
            ]),
            json!([
                "parameter 5 is undefined, which postgres.js does not send",
                490
            ]),
            json!([
                "parameter 4 is 'forty', which is not valid input for bigint",
                390
            ]),
        ]
    );
    let found = judged(
        "postgres",
        &sql[..3],
        &json!([[{"number": "0"}], [{"null": true}], [{"bigint": "5"}]]),
    );
    assert_eq!(
        found,
        [json!([
            "parameter 3 is 5n, which postgres.js cannot send as JSON",
            290
        ])]
    );
    let found = judged(
        "pg",
        &["SELECT 1 FROM t WHERE j = ", " AND n = ", " AND s = "],
        &json!([[{"date": true}], [{"bigint": "5"}, {"undefined": true}], [{"date": true}]]),
    );
    assert_eq!(
        found,
        [json!([
            "parameter 1 is '2024-01-02T03:04:05.000+00:00', which is not valid JSON",
            90
        ])]
    );
    let found = judged(
        "postgres",
        &["SELECT 1 FROM t WHERE d = ", " AND p = "],
        &json!([[{"date": true}], [{"string": "1.5"}, {"string": "much"}]]),
    );
    assert_eq!(
        found,
        [json!([
            "parameter 2 is 'much', which is not valid input for numeric",
            190
        ])]
    );
    let found = judged("postgres", &sql[..1], &json!([[{"number": "nope"}]]));
    assert_eq!(
        found,
        [json!([
            "parameter 1 is nope, which postgres.js cannot read as a date",
            90
        ])]
    );
    let ignored = check(
        "",
        &json!({"quasis": [{"raw": "SELECT 1 FROM t WHERE n = ", "start": 0}, {"raw": "", "start": 9}], "expressions": [{"start": 5, "end": 8, "members": [{"string": "x"}]}]}),
        &json!({"config": "[rules]\n\"param-type-mismatch\" = \"ignore\"\n"}),
    );
    assert_eq!(ignored["problems"].as_array().map(Vec::len), Some(1));
}

#[test]
fn only_null_is_judged_for_mysql2_and_better_sqlite3() {
    let request = |dialect: &str, member: Value| {
        let template = json!({
            "quasis": [{"raw": "SELECT id FROM users WHERE id = ", "start": 3}, {"raw": "", "start": 40}],
            "expressions": [{"start": 38, "end": 39, "members": [member]}],
            "target": {"skipTypeAnnotations": true},
        });
        check("", &template, &json!({"dialect": dialect}))["problems"].clone()
    };
    assert_eq!(request("mysql", json!({"string": "forty"})), json!([]));
    assert_eq!(request("sqlite", json!({"undefined": true})), json!([]));
    assert_eq!(request("sqlite", json!({"null": true})), json!([]));
}

#[test]
fn a_literal_beside_check_arms_is_in_every_row_type() {
    let sql = "SELECT kind, 'x' AS source, card FROM payments";
    let union = "{ kind: 'visa' | 'amex'; source: 'x'; card: string } | { kind: 'iban'; source: 'x'; card: null }";
    assert_eq!(check(sql, &json!({}), &json!({}))["type"], union);
}

#[test]
fn a_table_split_by_check_arms_is_a_union_of_row_types() {
    let sql = "SELECT kind, card, iban FROM payments";
    let union = "{ kind: 'visa' | 'amex'; card: string; iban: null } | { kind: 'iban'; card: null; iban: string }";
    let problems = |inner: &str, target: Value| {
        check(
            sql,
            &json!({"type_arguments": {"start": 3, "end": 9, "inner": inner}, "target": target}),
            &json!({}),
        )["problems"]
            .clone()
    };
    let expected = |union: &str| {
        json!([{"rule": "column-type-mismatch", "message": format!("Row type does not match the query: expected {union}"), "severity": "error", "autofix": true,
            "start": 3, "end": 9, "fix": [{"start": 3, "end": 9, "replacement": format!("<{union}>"), "title": format!("Annotate the row type {union}")}]}])
    };
    assert_eq!(problems(union, json!({})), json!([]));
    assert_eq!(
        problems("{ kind: 'iban'; card: null; iban: string } | { kind: 'visa'; card: string; iban: null } | { kind: 'amex'; card: string; iban: null } | { kind: 'cash'; card: null; iban: null }", json!({})),
        json!([])
    );
    assert_eq!(
        problems(
            "{ kind: 'visa' | 'amex' | 'iban'; card: string | null; iban: string | null }",
            json!({})
        ),
        json!([])
    );
    assert_eq!(
        problems("{ kind: 'visa' | 'amex'; card: string; iban: null } | { kind: 'iban'; card: string; iban: string }", json!({})),
        expected(union)
    );
    assert_eq!(
        problems("{ kind: 'visa'; card: string; iban: null } | { kind: 'iban'; card: null; iban: string }", json!({})),
        expected(union)
    );
    let listed = format!("({union})[]");
    assert_eq!(
        problems(&listed, json!({"transform": "{type}[]"})),
        json!([])
    );
    assert_eq!(
        problems(union, json!({"transform": "{type}[]"})),
        expected(&listed)
    );
    assert_eq!(
        problems("({ kind: 'iban'; card: null; iban: string } | { kind: 'visa'; card: string; iban: null } | { kind: 'amex'; card: string; iban: null })[]", json!({"transform": "{type}[]"})),
        json!([])
    );
    assert_eq!(
        problems("Array<{ kind: 'visa' | 'amex'; card: string; iban: null } | { kind: 'iban'; card: null; iban: string }>", json!({"transform": "{type}[]"})),
        expected(&listed)
    );
    assert_eq!(check(sql, &json!({}), &json!({}))["type"], union);
    let skipped = check(
        sql,
        &json!({"target": {"skipTypeAnnotations": true}}),
        &json!({}),
    );
    assert_eq!(
        skipped["type"],
        "{ kind: 'visa' | 'amex' | 'iban'; card: string | null; iban: string | null }"
    );
    let filtered = check(
        "SELECT kind, card, iban FROM payments WHERE card IS NOT NULL",
        &json!({}),
        &json!({}),
    );
    let same = check("SELECT label FROM tags", &json!({}), &json!({}));
    assert_eq!(same["type"], "{ label: string }");
    let constant = check("SELECT kind, 1 AS n FROM payments", &json!({}), &json!({}));
    assert_eq!(
        constant["type"],
        "{ kind: 'visa' | 'amex' | 'iban'; n: number }"
    );
    assert_eq!(
        filtered["type"],
        "{ kind: 'visa' | 'amex'; card: string; iban: null }"
    );
}

fn listed(driver: &str, sql: &[&str], expressions: &Value) -> Value {
    let quasis: Vec<Value> = sql
        .iter()
        .enumerate()
        .map(|(i, raw)| json!({"raw": raw, "start": 100 * i}))
        .collect();
    let expressions: Vec<Value> = expressions
        .as_array()
        .expect("array")
        .iter()
        .enumerate()
        .map(|(i, flags)| {
            let mut expression = flags.as_object().expect("object").clone();
            expression.insert("start".to_string(), json!(100 * i + 90));
            expression.insert("end".to_string(), json!(100 * i + 95));
            Value::Object(expression)
        })
        .collect();
    check(
        "",
        &json!({"quasis": quasis, "expressions": expressions}),
        &json!({"typescript": {"driver": driver}}),
    )
}

#[test]
fn a_list_helper_after_in_is_a_list_of_its_elements() {
    let list = json!([{"list": true, "members": [{"string": "1"}, {"string": "x"}]}]);
    let found = listed(
        "postgres",
        &["SELECT id FROM users WHERE id in\n", ""],
        &list,
    );
    assert_eq!(found["sql"], "SELECT id FROM users WHERE id in\n($1)");
    assert_eq!(
        found["problems"][0]["message"],
        "parameter 1 is 'x', which is not valid input for integer"
    );
    let negated = listed(
        "postgres",
        &["SELECT id FROM users WHERE id NOT IN ", ""],
        &json!([{"list": true}]),
    );
    assert_eq!(negated["sql"], "SELECT id FROM users WHERE id NOT IN ($1)");
    assert_eq!(negated["type"], "{ id: number }");
    assert_eq!(negated["problems"][0]["rule"], "stale-rewrite");
}

#[test]
fn a_list_helper_elsewhere_or_with_another_driver_leaves_the_query_unchecked() {
    let unchecked = json!({"problems": []});
    let list = json!([{"list": true}]);
    for (driver, sql) in [
        ("postgres", ["INSERT INTO users ", ""]),
        ("postgres", ["SELECT nope FROM users WHERE login ", ""]),
        ("pg", ["SELECT nope FROM users WHERE id IN ", ""]),
    ] {
        assert_eq!(listed(driver, &sql, &list), unchecked, "{driver} {sql:?}");
    }
}

#[test]
fn a_typed_value_after_in_is_rejected_with_the_form_that_works() {
    let typed = json!([{"typed": true}, {"typed": true}, {}]);
    let sql = [
        "SELECT id FROM users WHERE id IN ",
        " OR name not\n In ",
        " OR id IN ",
        "",
    ];
    let problems = |driver: &str| -> Vec<Value> {
        listed(driver, &sql, &typed)["problems"]
            .as_array()
            .expect("problems")
            .iter()
            .map(|p| json!([p["rule"], p["message"], p["start"]]))
            .collect()
    };
    let says = |keyword: &str, form: &str, start: usize| {
        json!(["rejected-query", format!("the driver sends this as one parameter, which PostgreSQL does not parse after `{keyword}`: use {form}"), start])
    };
    assert_eq!(
        problems("postgres"),
        [
            says("IN", "`IN ${sql(...)}`", 90),
            says("NOT IN", "`NOT IN ${sql(...)}`", 190)
        ]
    );
    assert_eq!(
        problems("pg"),
        [
            says("IN", "`= ANY(${...})`", 90),
            says("NOT IN", "`<> ALL(${...})`", 190)
        ]
    );
    let quiet = listed("postgres", &sql, &typed);
    assert!(quiet.get("type").is_none());
    let ignored = check(
        "",
        &json!({"quasis": [{"raw": "SELECT id FROM users WHERE id IN ", "start": 0}, {"raw": "", "start": 100}], "expressions": [{"start": 90, "end": 95, "typed": true}]}),
        &json!({"typescript": {"driver": "postgres"}, "config": "[rules]\n\"rejected-query\" = \"ignore\"\n"}),
    );
    assert_eq!(ignored["problems"][0]["rule"], "stale-rewrite");
    let sqlite = check(
        "",
        &json!({"quasis": [{"raw": "SELECT id FROM users WHERE id IN ", "start": 0}, {"raw": "", "start": 100}], "expressions": [{"start": 90, "end": 95, "typed": true}]}),
        &json!({"dialect": "sqlite", "typescript": {"driver": "better-sqlite3"}}),
    );
    assert_eq!(sqlite["problems"][0]["rule"], "stale-rewrite");
}

#[test]
fn only_a_value_right_after_the_in_of_a_list_is_judged() {
    let typed = json!([{"typed": true}, {"typed": true}]);
    for sql in [
        [
            "SELECT id FROM users WHERE position('a' IN ",
            ") > 0 AND id = ",
            "",
        ],
        [
            "SELECT id FROM users WHERE name = -- goes in\n",
            " AND id = ",
            "",
        ],
        ["SELECT id FROM users WHERE id = ", " AND name = 'in ", "'"],
    ] {
        let found = listed("postgres", &sql, &typed);
        assert_eq!(found["problems"][0]["rule"], "stale-rewrite", "{sql:?}");
    }
    let found = listed(
        "postgres",
        &["SELECT 'é😀' FROM users WHERE id = ", " AND id IN ", ""],
        &typed,
    );
    assert_eq!(found["problems"][0]["rule"], "rejected-query");
    assert_eq!(found["problems"][0]["start"], 190);
}
