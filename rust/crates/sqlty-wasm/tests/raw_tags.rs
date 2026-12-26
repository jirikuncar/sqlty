//! Tagged templates of Prisma and Slonik: `query` as the ESLint plugin asks it.

use serde_json::{json, Value};
use sqlty_wasm::run;

const DECIMAL: &str = "import(\"@prisma/client/runtime/client\").Decimal";
const SCHEMA: &str = "CREATE TYPE mood AS ENUM ('sad', 'ok'); CREATE EXTENSION hstore; \
    CREATE TABLE orders (id BIGINT PRIMARY KEY, total NUMERIC NOT NULL, note TEXT, \
    n INT NOT NULL, day DATE NOT NULL, data JSONB NOT NULL, key UUID NOT NULL, \
    took INTERVAL NOT NULL, mood MOOD NOT NULL, moods MOOD[] NOT NULL, tags HSTORE NOT NULL);";
const MYSQL: &str = "CREATE TABLE orders (id INT PRIMARY KEY, small SMALLINT UNSIGNED NOT NULL, \
    u INT UNSIGNED NOT NULL, big BIGINT NOT NULL, flag TINYINT(1) NOT NULL, b BOOLEAN NOT NULL, \
    d DECIMAL(5, 2) NOT NULL, x DOUBLE NOT NULL, at TIME NOT NULL, bits BIT(3) NOT NULL, \
    picks SET('p', 'q') NOT NULL, place POINT NOT NULL, note TEXT);";

struct Ask<'a> {
    driver: &'a str,
    dialect: &'a str,
    tag: &'a str,
}

const PRISMA: Ask = Ask {
    driver: "prisma",
    dialect: "postgres",
    tag: "prisma.$queryRaw",
};
const PRISMA_MYSQL: Ask = Ask {
    dialect: "mysql",
    ..PRISMA
};
const SLONIK: Ask = Ask {
    driver: "slonik",
    dialect: "postgres",
    tag: "sql.type()",
};

impl Ask<'_> {
    fn request(&self, sql: &str, expressions: &[Value], more: &Value) -> Value {
        let quasis: Vec<Value> = sql
            .split("{}")
            .enumerate()
            .map(|(i, raw)| json!({"raw": raw, "start": i * 100}))
            .collect();
        let expressions: Vec<Value> = expressions
            .iter()
            .enumerate()
            .map(|(i, expression)| {
                let mut expression = expression.clone();
                let (start, end) = (json!(i * 100 + 90), json!(i * 100 + 95));
                if let Some(object) = expression.as_object_mut() {
                    object.extend([("start".to_string(), start), ("end".to_string(), end)]);
                }
                expression
            })
            .collect();
        let schema = match self.dialect {
            "mysql" => MYSQL,
            _ => SCHEMA,
        };
        let mut request = json!({
            "op": "query",
            "schema": schema,
            "dialect": self.dialect,
            "typescript": {"driver": self.driver},
            "template": {"quasis": quasis, "expressions": expressions, "tag": {"start": 0, "end": 3, "name": self.tag}},
        });
        for (key, value) in more.as_object().into_iter().flatten() {
            let object = match key.as_str() {
                "target" | "type_arguments" | "call" => request.get_mut("template"),
                _ => Some(&mut request),
            };
            if let Some(Value::Object(object)) = object {
                object.insert(key.clone(), value.clone());
            }
        }
        serde_json::from_str(&run(&request.to_string())).unwrap_or_default()
    }

    fn typed(&self, expression: &str) -> String {
        let sql = format!("SELECT {expression} AS v FROM orders");
        let found = self.request(&sql, &[], &json!({}));
        let typed = text(&found, "/type");
        typed
            .strip_prefix("{ v: ")
            .and_then(|rest| rest.strip_suffix(" }[]"))
            .unwrap_or(&typed)
            .to_string()
    }

    fn problems(&self, sql: &str, expressions: &[Value]) -> Vec<(String, String)> {
        problems(&self.request(sql, expressions, &json!({})))
    }
}

fn problems(answer: &Value) -> Vec<(String, String)> {
    let problems = answer.get("problems").and_then(Value::as_array);
    problems
        .into_iter()
        .flatten()
        .map(|found| (text(found, "/rule"), text(found, "/message")))
        .collect()
}

fn text(value: &Value, path: &str) -> String {
    let found = value.pointer(path).and_then(Value::as_str);
    found.unwrap_or_default().to_string()
}

fn found(rule: &str, message: &str) -> Vec<(String, String)> {
    vec![(rule.to_string(), message.to_string())]
}

#[test]
fn prisma_types_each_postgres_column_as_its_adapter_reads_it() {
    for (sql, expected) in [
        ("n", "number"),
        ("n + 1", "number"),
        ("id", "bigint"),
        ("1::oid", "bigint"),
        ("1.5::float8", "number"),
        ("total", DECIMAL),
        ("1::money", DECIMAL),
        ("note", "string | null"),
        ("true", "boolean"),
        ("day", "Date"),
        ("'10:00'::time", "Date"),
        ("'10:00+00'::timetz", "Date"),
        ("now()", "Date"),
        ("'a'::bytea", "Uint8Array"),
        ("data", "unknown"),
        ("jsonb_build_object('a', n)", "{ a: number }"),
        ("key", "string"),
        ("current_database()", "string"),
        ("mood", "'sad' | 'ok'"),
        ("tags", "string"),
        ("moods", "string"),
        ("ARRAY[id]", "bigint[]"),
        ("ARRAY[total]", &format!("{DECIMAL}[]")),
        ("ARRAY[day]", "Date[]"),
        ("ARRAY[key]", "string[]"),
        ("ARRAY[note]", "string[]"),
        ("ARRAY['a'::bytea]", "Uint8Array[]"),
    ] {
        assert_eq!(PRISMA.typed(sql), expected, "{sql}");
    }
}

#[test]
fn prisma_types_each_mysql_column_as_its_adapter_reads_it() {
    for (sql, expected) in [
        ("id", "number"),
        ("small", "number"),
        ("u", "bigint"),
        ("big", "bigint"),
        ("flag", "number"),
        ("b", "number"),
        ("d", DECIMAL),
        ("x", "number"),
        ("at", "Date"),
        ("bits", "Uint8Array"),
        ("picks", "string[]"),
        ("place", "Uint8Array"),
        ("note", "string | null"),
        ("COUNT(*)", "bigint"),
        ("FLOOR(x)", "number"),
        ("(id)", "number"),
    ] {
        assert_eq!(PRISMA_MYSQL.typed(sql), expected, "{sql}");
    }
}

#[test]
fn an_integer_mysql_computes_may_be_a_bigint() {
    for sql in ["1", "id = 1", "id + 1", "COALESCE(id, 0)", "NOT b"] {
        assert_eq!(PRISMA_MYSQL.typed(sql), "number | bigint", "{sql}");
    }
    let typed = |sql: &str, more: &Value| PRISMA_MYSQL.request(sql, &[], more)["type"].clone();
    for sql in [
        "SELECT v FROM (SELECT id + 1 AS v FROM orders) AS t",
        "WITH t AS (SELECT id + 1 AS v FROM orders) SELECT * FROM t",
        "SELECT id AS v FROM orders UNION ALL SELECT 1",
    ] {
        assert_eq!(typed(sql, &json!({})), "{ v: number | bigint }[]", "{sql}");
    }
    assert_eq!(
        typed(
            "SELECT v FROM (SELECT id AS v FROM orders) AS t",
            &json!({})
        ),
        "{ v: number }[]"
    );
    let sql = "SELECT id + 1 AS v FROM orders";
    let set = json!({"typescript": {"driver": "prisma", "types": {"INT": "Count"}}});
    assert_eq!(typed(sql, &set), "{ v: Count }[]");
    let mysql2 = json!({"typescript": {"driver": "mysql2"}});
    assert_eq!(typed(sql, &mysql2), "{ v: number }");
}

#[test]
fn a_set_mysql_computes_may_be_text() {
    assert_eq!(PRISMA_MYSQL.typed("MAX(picks)"), "string | string[] | null");
    for (sql, expected) in [
        (
            "SELECT picks AS v FROM orders UNION SELECT picks FROM orders",
            "{ v: string | string[] }[]",
        ),
        (
            "SELECT v FROM (VALUES ROW(1), ROW(2)) AS t(v)",
            "{ v: number | bigint }[]",
        ),
    ] {
        let found = PRISMA_MYSQL.request(sql, &[], &json!({}));
        assert_eq!(text(&found, "/type"), expected, "{sql}");
    }
}

#[test]
fn a_tag_that_answers_a_count_has_no_columns_to_judge() {
    let execute = Ask {
        tag: "prisma.$executeRaw",
        ..PRISMA
    };
    let sql = "SELECT pg_advisory_lock(1)";
    assert_eq!(execute.problems(sql, &[]), []);
    assert_ne!(PRISMA.problems(sql, &[]), []);
    let unknown = execute.problems("SELECT nope FROM orders", &[]);
    assert_eq!(unknown[0].0, "unknown-column");
}

#[test]
fn a_column_prisma_cannot_read_is_an_unknown_type() {
    for (sql, spelled) in [
        ("took", "INTERVAL"),
        ("ARRAY[took]", "ARRAY<INTERVAL>"),
        ("'[1,2)'::int4range", "INT4RANGE"),
        ("ARRAY['10:00+00'::timetz]", "ARRAY<TIMETZ>"),
        ("ARRAY[ARRAY[1, 2]]", "ARRAY<ARRAY<INT>>"),
        ("pg_advisory_lock(1)", "VOID"),
    ] {
        let sql = format!("SELECT {sql} AS v FROM orders");
        let message = format!("column `v` is {spelled}, which Prisma cannot read: cast it to text");
        assert_eq!(
            PRISMA.problems(&sql, &[]).last(),
            found("unknown-type", &message).last(),
            "{sql}"
        );
    }
    let sql = "SELECT took FROM orders";
    let ignored = json!({"config": "[rules]\nunknown-type = \"ignore\"\n"});
    assert_eq!(
        PRISMA.request(sql, &[], &ignored)["type"],
        "{ took: unknown }[]"
    );
    let set = json!({"typescript": {"driver": "prisma", "types": {"INTERVAL": "never"}}});
    let answer = PRISMA.request(sql, &[], &set);
    assert_eq!(answer["type"], "{ took: never }[]");
    let pg = json!({"typescript": {"driver": "pg"}});
    assert_eq!(
        problems(&PRISMA.request(sql, &[], &pg))[0].0,
        "stale-rewrite"
    );
}

#[test]
fn a_row_type_is_an_array_unless_the_target_says_otherwise() {
    let sql = "SELECT n FROM orders";
    let own = json!({"target": {"transform": "Row<{type}>"}});
    assert_eq!(PRISMA.request(sql, &[], &own)["type"], "Row<{ n: number }>");
    let written = |inner: &str| {
        problems(&PRISMA.request(
            sql,
            &[],
            &json!({"type_arguments": {"start": 3, "end": 9, "inner": inner}}),
        ))
    };
    assert_eq!(written("{ n: number }[]"), []);
    assert_eq!(
        written("{ n: string }[]"),
        found(
            "column-type-mismatch",
            "column `n` is number, but `n` in the row type is string"
        )
    );
}

#[test]
fn a_driver_serves_only_its_dialects() {
    let sqlite = Ask {
        dialect: "sqlite",
        ..PRISMA
    };
    assert_eq!(
        sqlite.request("SELECT 1", &[], &json!({}))["error"],
        "driver \"prisma\" does not fit dialect \"sqlite\"; use \"better-sqlite3\""
    );
}

#[test]
fn prisma_values_are_judged_as_node_postgres_or_mysql2_sends_them() {
    let sql = "SELECT n FROM orders WHERE n = {}";
    let text = [json!({"types": ["string"], "members": [{"string": "x"}]})];
    assert_eq!(
        PRISMA.problems(sql, &text),
        found(
            "param-type-mismatch",
            "parameter 1 is 'x', which is not valid input for integer"
        )
    );
    let missing = [json!({"types": ["undefined"], "members": [{"undefined": true}]})];
    assert_eq!(PRISMA.problems(sql, &missing)[0].0, "stale-rewrite");
    let mysql = PRISMA_MYSQL.problems("SELECT id FROM orders WHERE id = {}", &text);
    assert_eq!(mysql[0].0, "stale-rewrite");
}

#[test]
fn sql_of_unknown_text_leaves_the_template_unchecked() {
    let unchecked = |ask: &Ask, expression: &Value| {
        ask.request(
            "SELECT nope FROM orders WHERE {}",
            std::slice::from_ref(expression),
            &json!({}),
        ) == json!({"problems": []})
    };
    for expression in [
        json!({"types": ["Sql"]}),
        json!({"types": ["undefined", "Sql"]}),
        json!({"names": ["Prisma.join()"]}),
        json!({"names": ["Prisma.empty"]}),
        json!({"names": ["id", "Prisma.empty"]}),
        json!({"names": [PRISMA.tag]}),
    ] {
        assert!(unchecked(&PRISMA, &expression), "{expression}");
    }
    for expression in [
        json!({"types": ["FragmentSqlToken"]}),
        json!({"types": ["ListSqlToken"]}),
        json!({"names": ["sql.identifier()"]}),
    ] {
        assert!(unchecked(&SLONIK, &expression), "{expression}");
    }
    for expression in [
        json!({"types": ["string"], "names": ["Prisma.join()"]}),
        json!({"names": ["db.join()"]}),
        json!({"names": ["join"]}),
        json!({}),
    ] {
        assert!(!unchecked(&PRISMA, &expression), "{expression}");
        assert!(!unchecked(&SLONIK, &expression), "{expression}");
    }
}

#[test]
fn an_array_after_in_names_the_form_each_driver_takes() {
    let sql = "SELECT n FROM orders WHERE n IN {} OR n NOT IN {}";
    let list = json!({"types": ["Array"]});
    let says = |driver: &str| -> Vec<String> {
        let ask = Ask { driver, ..PRISMA };
        ask.problems(sql, &[list.clone(), list.clone()])
            .into_iter()
            .filter(|(rule, _)| rule == "rejected-query")
            .filter_map(|(_, message)| Some(message.split_once(": use ")?.1.to_string()))
            .collect()
    };
    let forms: [(&str, &str, &[&str]); 5] = [
        (
            "typescript.postgres.templates",
            "postgres",
            &["`IN ${sql(...)}`", "`NOT IN ${sql(...)}`"],
        ),
        (
            "typescript.pg.templates",
            "pg",
            &["`= ANY(${...})`", "`<> ALL(${...})`"],
        ),
        (
            "typescript.prisma.templates",
            "prisma",
            &[
                "`IN (${Prisma.join(...)})`",
                "`NOT IN (${Prisma.join(...)})`",
            ],
        ),
        (
            "typescript.slonik.templates",
            "slonik",
            &["`= ANY(${sql.array(...)})`", "`<> ALL(${sql.array(...)})`"],
        ),
        ("typescript.prisma-8.templates", "prisma-8", &[]),
    ];
    for (entry, driver, expected) in forms {
        assert_eq!(says(driver), expected, "{entry}");
    }
    let single = "SELECT n FROM orders WHERE n IN ({})";
    assert_eq!(
        PRISMA.problems(single, std::slice::from_ref(&list))[0].0,
        "stale-rewrite"
    );
    let mysql = "SELECT id FROM orders WHERE id IN {}";
    let found = PRISMA_MYSQL.problems(mysql, std::slice::from_ref(&list));
    assert!(found.iter().all(|(rule, _)| rule != "rejected-query"));
    let token = json!({"types": ["ArraySqlToken"]});
    assert_eq!(
        SLONIK.problems("SELECT n FROM orders WHERE n IN {}", &[token]),
        []
    );
}

#[test]
fn slonik_checks_the_sql_and_writes_no_row_type() {
    let answer = SLONIK.request("SELECT id, note FROM orders", &[], &json!({}));
    assert_eq!(answer["problems"], json!([]));
    assert!(answer.get("type").is_none());
    assert!(answer["columns"][0].get("type").is_none());
    assert_eq!(
        SLONIK.problems("SELECT totl FROM orders", &[]),
        found(
            "unknown-column",
            "column `totl` does not exist in `orders`; did you mean `total`?"
        )
    );
}

#[test]
fn slonik_value_tokens_are_the_sql_they_render() {
    for (token, sql_type) in [
        ("DateSqlToken", json!("DATE")),
        ("TimestampSqlToken", json!("TIMESTAMPTZ")),
        ("IntervalSqlToken", json!("INTERVAL")),
        ("UuidSqlToken", json!("UUID")),
        ("JsonSqlToken", json!("JSON")),
        ("JsonBinarySqlToken", json!("JSONB")),
        ("BinarySqlToken", Value::Null),
        ("ArraySqlToken", Value::Null),
    ] {
        let answer = SLONIK.request("SELECT {} AS v", &[json!({"types": [token]})], &json!({}));
        assert_eq!(answer["columns"][0]["sql_type"], sql_type, "{token}");
    }
}

#[test]
fn slonik_throws_on_a_date_and_on_undefined() {
    let sql = "SELECT n FROM orders WHERE day = {}";
    for (member, message) in [
        ("date", "parameter 1 is a Date, which Slonik does not send"),
        (
            "undefined",
            "parameter 1 is undefined, which Slonik does not send",
        ),
    ] {
        let value = json!({"types": ["Date"], "members": [{member: true}]});
        assert_eq!(
            SLONIK.problems(sql, &[value]),
            found("param-type-mismatch", message)
        );
    }
    let text = json!({"types": ["string"], "members": [{"string": "2024-01-02"}, {"null": true}]});
    assert_eq!(SLONIK.problems(sql, &[text]), []);
}

#[test]
fn the_drivers_op_tells_the_plugin_which_tags_write_a_fragment() {
    let answer: Value =
        serde_json::from_str(&run(r#"{"op": "drivers", "language": "typescript"}"#)).expect("JSON");
    let drivers = answer["drivers"].as_array().expect("drivers");
    let tags = |name: &str| {
        drivers
            .iter()
            .find(|driver| driver["name"] == name)
            .map(|driver| driver["fragment_tags"].clone())
    };
    assert_eq!(tags("slonik"), Some(json!(["fragment"])));
    assert_eq!(tags("prisma"), Some(json!([])));
    assert_eq!(tags("pgx"), None);
}

const PRISMA_8: Ask = Ask {
    driver: "prisma-8",
    dialect: "postgres",
    tag: "db.raw.sql",
};

fn declared(sql: &str, name: &str, value: &Value) -> Value {
    let entries = json!([{"key": name, "start": 500, "end": 520, "value_start": 503, "value_end": 519, "value": value}]);
    let call = json!({"name": "returnsRow", "entries": entries});
    let config = "[rules]\nredundant-optional = \"warn\"\n";
    PRISMA_8.request(sql, &[], &json!({"call": call, "config": config}))
}

fn judged(sql: &str, value: &Value) -> Vec<(String, String, String)> {
    let answer = declared(&format!("SELECT {sql} AS v FROM orders"), "v", value);
    let problems = answer.get("problems").and_then(Value::as_array);
    problems
        .into_iter()
        .flatten()
        .map(|p| {
            assert_eq!(p.get("start"), Some(&json!(500)));
            assert_eq!(p.get("end"), Some(&json!(520)));
            let fix = p.pointer("/fix/0").map(|fix| {
                assert_eq!(fix.get("start"), Some(&json!(503)));
                assert_eq!(fix.get("end"), Some(&json!(519)));
                format!("v: {}", text(fix, "/replacement"))
            });
            let fix = fix.unwrap_or_default();
            (text(p, "/rule"), text(p, "/message"), fix)
        })
        .collect()
}

#[test]
fn each_codec_entry_decodes_its_types_and_reports_another() {
    let cases = [
        ("typescript.prisma-8.codec-bool", "pg/bool@1", "true", "n"),
        ("typescript.prisma-8.codec-int32", "pg/int4@1", "n", "id"),
        (
            "typescript.prisma-8.codec-int64",
            "pg/int8@1",
            "id",
            "total",
        ),
        (
            "typescript.prisma-8.codec-float",
            "pg/float8@1",
            "1.5::float8",
            "day",
        ),
        (
            "typescript.prisma-8.codec-bignumber",
            "pg/numeric-bignumber@1",
            "total",
            "day",
        ),
        (
            "typescript.prisma-8.codec-money",
            "pg/money@1",
            "1::money",
            "day",
        ),
        (
            "typescript.prisma-8.codec-bytea",
            "pg/bytea@1",
            "'a'::bytea",
            "key",
        ),
        (
            "typescript.prisma-8.codec-json",
            "pg/jsonb@1",
            "data",
            "key",
        ),
        (
            "typescript.prisma-8.codec-date",
            "pg/date-string@1",
            "day",
            "now()",
        ),
        (
            "typescript.prisma-8.codec-date-temporal",
            "pg/date-temporal@1",
            "day",
            "n",
        ),
        (
            "typescript.prisma-8.codec-time",
            "pg/time-string@1",
            "'10:00'::time",
            "day",
        ),
        (
            "typescript.prisma-8.codec-time-temporal",
            "pg/time-temporal@1",
            "'10:00+00'::timetz",
            "day",
        ),
        (
            "typescript.prisma-8.codec-timetz",
            "pg/timetz@1",
            "'10:00+00'::timetz",
            "day",
        ),
        (
            "typescript.prisma-8.codec-timestamp",
            "pg/timestamp-date@1",
            "day",
            "now()",
        ),
        (
            "typescript.prisma-8.codec-timestamp-temporal",
            "pg/timestamp-temporal@1",
            "now()",
            "n",
        ),
        (
            "typescript.prisma-8.codec-timestamptz",
            "pg/timestamptz-date@1",
            "now()",
            "day",
        ),
        (
            "typescript.prisma-8.codec-interval",
            "pg/interval@1",
            "took",
            "day",
        ),
    ];
    for (entry, codec, fits, other) in cases {
        assert_eq!(judged(fits, &json!(codec)), [], "{entry}");
        let found = judged(other, &json!(codec));
        assert_eq!(found[0].0, "column-type-mismatch", "{entry}");
        assert_eq!(found.len(), 1, "{entry}");
    }
}

#[test]
fn a_declared_column_is_rewritten_to_what_the_query_returns() {
    let row = |rule: &str, message: &str, fix: &str| {
        (rule.to_string(), message.to_string(), fix.to_string())
    };
    assert_eq!(
        judged("id", &json!("pg/int4@1")),
        [row(
            "column-type-mismatch",
            "column `v` is BIGINT, which `pg/int4@1` does not decode: declare `pg/int8@1`",
            "v: \"pg/int8@1\""
        )]
    );
    assert_eq!(
        judged("note", &json!("pg/text@1")),
        [row(
            "nullable-mismatch",
            "column `v` can be NULL: declare `nullable: true`",
            "v: { codecId: \"pg/text@1\", nullable: true }"
        )]
    );
    assert_eq!(
        judged("n", &json!({"codecId": "pg/int4@1", "nullable": true})),
        [row(
            "redundant-optional",
            "column `v` is never NULL: drop `nullable: true`",
            "v: \"pg/int4@1\""
        )]
    );
    assert_eq!(
        judged("note", &json!({"codecId": "pg/int4@1"})),
        [
            row(
                "column-type-mismatch",
                "column `v` is TEXT, which `pg/int4@1` does not decode: declare `pg/text@1`",
                "v: { codecId: \"pg/text@1\", nullable: true }"
            ),
            row(
                "nullable-mismatch",
                "column `v` can be NULL: declare `nullable: true`",
                ""
            )
        ]
    );
    assert_eq!(
        judged("ARRAY[n]", &json!("pg/int4@1")),
        [row(
            "column-type-mismatch",
            "column `v` is ARRAY<INT>, which `pg/int4@1` does not decode",
            ""
        )]
    );
}

#[test]
fn what_prisma_8_may_mean_is_not_reported() {
    for (sql, value) in [
        ("note", json!({"codecId": "pg/text@1", "nullable": true})),
        ("mood", json!("pg/int4@1")),
        ("id", json!("app/id@1")),
        ("id", json!("pg/text@1")),
        ("id", Value::Null),
        ("id", json!({"codecId": 1})),
    ] {
        assert_eq!(judged(sql, &value), [], "{sql} {value}");
    }
    let text = json!("pg/text@1");
    assert_eq!(
        declared("SELECT * FROM orders", "nope", &text)["problems"][0]["message"],
        "`nope` in `returnsRow` matches no column of the query"
    );
    let elsewhere = declared("SELECT * FROM elsewhere", "nope", &text);
    assert!(problems(&elsewhere)
        .iter()
        .all(|(rule, _)| rule != "column-name-mismatch"));
    let call = |name: &str| {
        let entries = json!([{"key": "nope", "start": 1, "end": 2, "value": "pg/text@1"}]);
        json!({"call": {"name": name, "entries": entries}})
    };
    let sql = "SELECT nope FROM orders";
    assert_eq!(
        PRISMA_8.request(sql, &[], &call("returns")),
        json!({"problems": []})
    );
    assert_eq!(
        PRISMA_8.request(sql, &[], &call("affectedCount"))["problems"][0]["rule"],
        "unknown-column"
    );
    assert_eq!(
        PRISMA_8.request("SELECT n FROM orders", &[], &call("build"))["problems"],
        json!([])
    );
}

#[test]
fn prisma_8_takes_values_and_leaves_other_sql_unchecked() {
    let sql = "SELECT nope FROM orders WHERE n = {}";
    for expression in [
        json!({"types": ["number"]}),
        json!({"types": ["string", "ParamRef"]}),
        json!({"names": ["param()"]}),
        json!({}),
    ] {
        assert_eq!(PRISMA_8.problems(sql, &[expression])[0].0, "unknown-column");
    }
    for expression in [
        json!({"types": ["Expression"]}),
        json!({"types": ["null"]}),
        json!({"names": ["fns.raw"]}),
    ] {
        assert_eq!(PRISMA_8.problems(sql, &[expression]), []);
    }
}

#[test]
fn a_prisma_row_type_may_be_written_another_way() {
    let written = |inner: &str| {
        let sql = "SELECT id, d FROM orders";
        let more = json!({"type_arguments": {"start": 3, "end": 9, "inner": inner}});
        problems(&PRISMA_MYSQL.request(sql, &[], &more))
    };
    for inner in [
        "Array<{ id: number; d: Decimal }>",
        "ReadonlyArray<{ id: number; d: import(\"@prisma/client/runtime/client\").Decimal }>",
        "{ id: number; d: Decimal }[]",
    ] {
        assert_eq!(written(inner), [], "{inner}");
    }
    let wrong = |inner: &str| written(inner).into_iter().map(|(rule, _)| rule);
    let mismatch = ["column-type-mismatch"];
    for inner in [
        "Array<{ id: string; d: Decimal }>",
        "Array<{ id: number; d: Decimal } | { id: string; d: Decimal }>",
        "Array<{ id: number; d: Decimal }> | null",
        "{ id: number; d: Decimal }",
    ] {
        assert!(wrong(inner).eq(mismatch), "{inner}");
    }
}
