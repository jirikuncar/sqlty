use crate::support::*;
use sqlty_sql::analyzer::*;

fn infer(sql: &str) -> Option<String> {
    infer_type(sql, "postgres", None)
}

#[test]
fn sum_of_a_column_missing_from_the_schema_is_untyped() {
    let (schema, _) = load_schema_with_skipped("CREATE TABLE users (id INT)", "postgres");
    let (columns, diagnostics) =
        analyze_with_diagnostics("SELECT SUM(nope) FROM users", "postgres", Some(&schema));
    assert_eq!(columns.unwrap()[0].python_type, None);
    assert_eq!(diagnostics[0].rule.name(), "unknown-column");
}

#[test]
fn unparsed_statements_that_set_keys_or_types_are_skipped() {
    let long = format!(
        "ALTER TABLE t ADD CONSTRAINT {} UNIQUE (id) FOO",
        "c".repeat(80)
    );
    let schema = format!(
        "CREATE TABLE t (id INT, meta TEXT);
         ALTER TABLE t ALTER COLUMN meta SET NOT NULL FOO;
         ALTER TABLE t ALTER COLUMN meta SET STATISTICS 200;
         CREATE TYPE mood AS ENUM ('a') FOO;
         GRANT SELECT ON t TO someone FOO;
         {long};"
    );
    let (_, skipped) = load_schema_with_skipped(&schema, "postgres");
    assert_eq!(
        skipped,
        [
            (
                "statement",
                "ALTER TABLE t ALTER COLUMN meta SET NOT NULL FOO".to_string()
            ),
            (
                "statement",
                "CREATE TYPE mood AS ENUM ('a') FOO".to_string()
            ),
            ("statement", format!("{}...", &long[..80])),
        ]
    );
}

#[test]
fn dml_returning_types_its_columns() {
    assert_eq!(
        infer("DELETE FROM t RETURNING id::INTEGER").as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(
        infer("WITH x AS (SELECT 1) UPDATE t SET a = 1 RETURNING id::INTEGER").as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(infer("INSERT INTO t SELECT a::INTEGER FROM u"), None);
    assert_eq!(
        infer(
            "INSERT INTO t (a) VALUES (1) ON CONFLICT (a) WHERE b = 'x' DO NOTHING RETURNING a::INTEGER"
        )
        .as_deref(),
        Some("tuple[int]")
    );
}

#[test]
fn an_empty_target_list_has_no_columns() {
    assert_eq!(
        infer("SELECT FROM t FOR UPDATE").as_deref(),
        Some("tuple[()]")
    );
    assert_eq!(infer("SELECT FROM t").as_deref(), Some("tuple[()]"));
}

#[test]
fn columns_keep_schema_order_and_canonical_types() {
    let schema = Some(load_schema(
        "CREATE TABLE users (id INTEGER NOT NULL, score NUMERIC(10,2) NOT NULL, tags TEXT[] NOT NULL)",
        "postgres",
    ));
    assert_eq!(
        expand_star("SELECT * FROM users", "postgres", schema.as_deref()).as_deref(),
        Some("SELECT id::INT, score::DECIMAL(10, 2), tags::ARRAY<TEXT> FROM users")
    );
    assert_eq!(
        infer_type("SELECT * FROM users", "postgres", schema.as_deref()).as_deref(),
        Some("tuple[int, decimal.Decimal, list[str]]")
    );
}

fn names(sql: &str) -> Vec<String> {
    names_in(sql, "postgres")
}

#[test]
fn unaliased_columns_are_named_as_postgres_names_them() {
    assert_eq!(
        names("SELECT NOT active, -n, -1, n::INT, COUNT(*), lower(x), f(x) FROM t"),
        ["?column?", "?column?", "?column?", "n", "count", "lower", "f"]
    );
}

#[test]
fn mysql_column_types_map_to_python() {
    let schema = Some(load_schema(
        "CREATE TABLE t (a INT3 ZEROFILL, b INT ZEROFILL UNSIGNED, \
         c INT SIGNED ZEROFILL, d MIDDLEINT(8) UNSIGNED)",
        "mysql",
    ));
    let types: Vec<_> = analyze_select("SELECT * FROM t", "mysql", schema.as_deref())
        .unwrap()
        .into_iter()
        .map(|col| col.sql_type.unwrap())
        .collect();
    assert_eq!(types, ["UMEDIUMINT", "UINT", "UINT", "UMEDIUMINT(8)"]);
    assert_eq!(
        expand_star("SELECT * FROM t", "mysql", schema.as_deref()).as_deref(),
        Some("SELECT a, b, c, d FROM t"),
        "MySQL has no `::`"
    );
    assert_eq!(
        names_in("SELECT 1 zerofill", "mysql"),
        ["zerofill"],
        "queries are not respelled"
    );
}

fn names_in(sql: &str, dialect: &str) -> Vec<String> {
    analyze_select(sql, dialect, None)
        .unwrap()
        .into_iter()
        .map(|col| col.name)
        .collect()
}

#[test]
fn question_mark_placeholders_are_read() {
    assert_eq!(
        infer("SELECT a::INT FROM t WHERE id = ? AND b ?| array['x']").as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(
        infer("SELECT a::INT FROM t WHERE b ? 'x'").as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(infer("SELECT a::INT FROM t WHERE b ? 'x' AND id = ?"), None);
}

#[test]
fn dialect_type_aliases_map_to_one_type() {
    let types = |columns: &str, dialect: &str| -> Vec<String> {
        let schema = Some(load_schema(&format!("CREATE TABLE t ({columns})"), dialect));
        analyze_select("SELECT * FROM t", dialect, schema.as_deref())
            .unwrap()
            .into_iter()
            .map(|col| col.sql_type.unwrap())
            .collect()
    };
    assert_eq!(
        types("a INT64, b FLOAT64", "bigquery"),
        ["BIGINT", "DOUBLE"]
    );
    assert_eq!(
        types("a Int8, b INT8", "clickhouse"),
        ["TINYINT", "TINYINT"]
    );
    assert_eq!(types("a INT8", "postgres"), ["BIGINT"]);
    assert_eq!(types("a UNIQUEIDENTIFIER", "tsql"), ["UUID"]);
}

#[test]
fn star_expansion_casts_only_where_the_dialect_has_a_cast_operator() {
    let expand = |dialect: &str| {
        let schema = Some(load_schema("CREATE TABLE t (a INTEGER, b TEXT)", dialect));
        expand_star("SELECT * FROM t", dialect, schema.as_deref())
    };
    for dialect in ["postgres", "duckdb", "snowflake"] {
        assert_eq!(
            expand(dialect).as_deref(),
            Some("SELECT a::INT, b::TEXT FROM t"),
            "{dialect}"
        );
    }
    for dialect in ["mysql", "sqlite", "bigquery", "tsql"] {
        assert_eq!(
            expand(dialect).as_deref(),
            Some("SELECT a, b FROM t"),
            "{dialect}"
        );
    }
}

#[test]
fn sum_of_a_column_of_an_unknown_table_is_untyped() {
    let schema = Some(load_schema("CREATE TABLE users (id INT)", "postgres"));
    assert_eq!(
        infer_type("SELECT SUM(nope) FROM users", "postgres", schema.as_deref()),
        None
    );
}

#[test]
fn ctes_and_derived_tables_give_their_columns() {
    let schema = Some(load_schema(
        "CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL, born DATE NOT NULL)",
        "postgres",
    ));
    let infer = |sql: &str| infer_type(sql, "postgres", schema.as_deref());
    assert_eq!(
        infer("WITH r AS (SELECT id, name FROM users) SELECT id, name FROM r").as_deref(),
        Some("tuple[int, str]")
    );
    assert_eq!(
        infer("WITH r(a, b) AS (SELECT id, name FROM users) SELECT b, a FROM r").as_deref(),
        Some("tuple[str, int]")
    );
    assert_eq!(
        infer("WITH a AS (SELECT id FROM users), b AS (SELECT id FROM a) SELECT * FROM b")
            .as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(
        infer("SELECT t.* FROM (SELECT name, born FROM users) t").as_deref(),
        Some("tuple[str, datetime.date]")
    );
    assert_eq!(
        infer("SELECT x FROM (SELECT id FROM users) t(x)").as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(
        infer("SELECT u.id, o.name FROM users u JOIN LATERAL (SELECT name FROM users WHERE id = u.id) o ON true")
            .as_deref(),
        Some("tuple[int, str]")
    );
    assert_eq!(
        infer("WITH n AS (INSERT INTO users (name) VALUES ('a') RETURNING id, name) SELECT id, name FROM n")
            .as_deref(),
        Some("tuple[int, str]")
    );
    assert_eq!(
        infer("WITH RECURSIVE c AS (SELECT id FROM users UNION ALL SELECT id FROM c) SELECT id FROM c")
            .as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(
        infer("WITH users AS (SELECT 1 AS other) SELECT id FROM users"),
        None
    );
}

fn diagnose(sql: &str) -> Vec<(&'static str, String)> {
    let schema = Some(load_schema(
        "CREATE TABLE a (id INT, n INT, g RASTER); CREATE TABLE b (id INT, t TEXT);",
        "postgres",
    ));
    analyze_with_diagnostics(sql, "postgres", schema.as_deref())
        .1
        .into_iter()
        .map(|found| (found.rule.name(), found.message))
        .collect()
}

fn rules(sql: &str) -> Vec<&'static str> {
    diagnose(sql).into_iter().map(|(rule, _)| rule).collect()
}

fn subjects(sql: &str) -> Vec<(&'static str, Option<String>, Option<String>)> {
    let schema = Some(load_schema(
        "CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL);\
         CREATE TABLE orders (id BIGINT PRIMARY KEY, user_id BIGINT NOT NULL REFERENCES users (id),\
         status TEXT NOT NULL)",
        "postgres",
    ));
    analyze_with_diagnostics(sql, "postgres", schema.as_deref())
        .1
        .into_iter()
        .map(|found| (found.rule.name(), found.table, found.column))
        .collect()
}

#[test]
fn name_diagnostics_name_their_table_and_column() {
    let some = |name: &str| Some(name.to_string());
    let cases = [
        (
            "SELECT u.nope FROM users u",
            vec![("unknown-column", some("users"), some("nope"))],
        ),
        (
            "SELECT naïve FROM users",
            vec![("unknown-column", some("users"), some("naïve"))],
        ),
        (
            "SELECT x.id FROM users u",
            vec![("unknown-table", some("x"), some("id"))],
        ),
        (
            "SELECT id FROM missing",
            vec![("unknown-table", some("missing"), None)],
        ),
        (
            "SELECT id FROM users u JOIN orders o ON o.user_id = u.id",
            vec![("ambiguous-column", None, some("id"))],
        ),
        (
            "INSERT INTO orders (id, user_id) VALUES (1, 2)",
            vec![("insert-missing-column", some("orders"), some("status"))],
        ),
        (
            "SELECT my_udf(id) FROM users",
            vec![("unknown-function", None, None)],
        ),
    ];
    for (sql, expected) in cases {
        assert_eq!(subjects(sql), expected, "{sql}");
    }
}

#[test]
fn unknown_names_are_reported() {
    assert_eq!(rules("SELECT nope FROM a"), ["unknown-column"]);
    assert_eq!(rules("SELECT x.id FROM a"), ["unknown-table"]);
    assert_eq!(rules("SELECT id FROM a CROSS JOIN b"), ["ambiguous-column"]);
    assert_eq!(rules("SELECT id FROM missing"), ["unknown-table"]);
    assert_eq!(rules("SELECT frob(n) FROM a"), ["unknown-function"]);
    assert_eq!(rules("SELECT n::mood FROM a"), ["unknown-type"]);
    assert_eq!(rules("SELECT g FROM a"), ["unknown-type"]);
    assert!(rules("SELECT id, t FROM b UNION TABLE b").is_empty());
}

#[test]
fn known_names_report_nothing() {
    for sql in [
        "SELECT id FROM a JOIN b USING (id)",
        "SELECT id FROM a NATURAL JOIN b",
        "WITH c AS (SELECT n AS k FROM a) SELECT k FROM c",
        "SELECT s.k FROM (SELECT n AS k FROM a) s",
        "SELECT (SELECT max(b.id) FROM b WHERE b.id = a.id) FROM a",
        "SELECT a.id, l.m FROM a, LATERAL (SELECT max(b.id) AS m FROM b WHERE b.id = a.id) l",
        "SELECT A.ID, \"n\" FROM A",
        "SELECT NULL, $1",
    ] {
        assert!(rules(sql).is_empty(), "{sql}: {:?}", diagnose(sql));
    }
    assert_eq!(
        rules("SELECT path FROM ST_Dump(NULL) AS d"),
        ["unknown-function", "unsupported-syntax"]
    );
}

fn underlined(sql: &str) -> Vec<(&'static str, Option<&str>)> {
    let schema = Some(load_schema(
        "CREATE TABLE a (id INT, n INT, g RASTER); CREATE TABLE b (id INT, t TEXT);",
        "postgres",
    ));
    analyze_with_diagnostics(sql, "postgres", schema.as_deref())
        .1
        .into_iter()
        .map(|found| (found.rule.name(), found.span.map(|span| &sql[span])))
        .collect()
}

#[test]
fn name_diagnostics_underline_the_name() {
    assert_eq!(
        underlined("--sql\nSELECT nope FROM a"),
        [("unknown-column", Some("nope"))]
    );
    assert_eq!(
        underlined("SELECT a.nope FROM a"),
        [("unknown-column", Some("a.nope"))]
    );
    assert_eq!(
        underlined("SELECT \"nopé\" FROM a"),
        [("unknown-column", Some("\"nopé\""))]
    );
    assert_eq!(
        underlined("SELECT id FROM a CROSS JOIN b"),
        [("ambiguous-column", Some("id"))]
    );
    assert_eq!(
        underlined("SELECT id\nFROM a CROSS JOIN missing"),
        [("unknown-table", Some("missing"))]
    );
    assert_eq!(
        underlined("SELECT upper(frob(n)) FROM a"),
        [("unknown-function", Some("frob"))]
    );
    assert_eq!(
        underlined("SELECT n::mood FROM a"),
        [("unknown-type", None)]
    );
    assert_eq!(
        underlined("SELECT %(who)s, nope FROM a"),
        [("unknown-column", Some("nope"))]
    );
    assert_eq!(
        underlined("SELECT %s, %s, nope FROM a"),
        [("unknown-column", Some("nope"))]
    );
    assert_eq!(
        underlined("SELECT ?, nope FROM a"),
        [("unknown-column", Some("nope"))]
    );
    let many = format!("SELECT {}nope FROM a WHERE n IN (?)", "?, ".repeat(10));
    assert_eq!(underlined(&many), [("unknown-column", Some("nope"))]);
}

#[test]
fn name_rules_need_a_schema() {
    let found = analyze_with_diagnostics("SELECT nope, id FROM a CROSS JOIN b", "postgres", None).1;
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn rarer_star_expansions_and_result_stars() {
    let schema = Some(load_schema(
        "CREATE TABLE t (a INT); CREATE TABLE u (b INT)",
        "mysql",
    ));
    let expand = |sql: &str| expand_star(sql, "mysql", schema.as_deref());
    assert_eq!(expand("WITH c AS (SELECT 1 AS x) SELECT * FROM c, t"), None);
    assert_eq!(expand("SELECT * FROM t, (SELECT 1 AS x) s"), None);
    assert_eq!(expand("SELECT 1"), None);
    assert_eq!(
        expand("SELECT * FROM t, u").as_deref(),
        Some("SELECT t.a, u.b FROM t, u")
    );
    let stars = |sql: &str| parse(sql, "postgres").result_stars();
    assert_eq!(stars("CREATE TABLE x (a INT)"), Some(vec![]));
    assert_eq!(
        stars("(SELECT * FROM t) UNION SELECT a FROM t"),
        Some(vec!["SELECT *".to_string()])
    );
}

#[test]
fn mysql_full_text_relevance_is_a_double() {
    let (schema, _) = load_schema_with_skipped(
        "CREATE TABLE t (body TEXT NOT NULL, FULLTEXT (body))",
        "mysql",
    );
    let (columns, _) = analyze_with_diagnostics(
        "SELECT MATCH(body) AGAINST('x') AS a FROM t",
        "mysql",
        Some(&schema),
    );
    assert_eq!(columns.unwrap()[0].sql_type.as_deref(), Some("DOUBLE"));
}

#[test]
fn a_star_over_more_than_64_merging_joins_is_untyped() {
    let schema = load_schema_with_skipped("CREATE TABLE t (a int NOT NULL);", "postgres").0;
    let natural = |n: usize| {
        let joins: String = (1..n).map(|i| format!(" NATURAL JOIN t t{i}")).collect();
        format!("SELECT * FROM (t t0{joins})")
    };
    assert_eq!(
        infer_type(&natural(64), "postgres", Some(&schema)).as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(infer_type(&natural(65), "postgres", Some(&schema)), None);
}

#[test]
fn update_narrowing_folds_unquoted_set_columns() {
    let schema = load_schema_with_skipped("CREATE TABLE t (name TEXT);", "postgres").0;
    let infer = |sql: &str| infer_type(sql, "postgres", Some(&schema));
    assert_eq!(
        infer("UPDATE t SET Name = NULL WHERE name IS NOT NULL RETURNING name").as_deref(),
        Some("tuple[str | None]")
    );
    assert_eq!(
        infer("UPDATE t SET NAME = 'x' RETURNING name").as_deref(),
        Some("tuple[str]")
    );
}

const MAX_COLUMNS: usize = 4096;

fn wide_function(columns: usize) -> Schema {
    let columns: Vec<String> = (0..columns).map(|i| format!("c{i} int")).collect();
    load_schema(
        &format!(
            "CREATE FUNCTION f() RETURNS TABLE ({}) AS 'SELECT 1' LANGUAGE sql;",
            columns.join(", ")
        ),
        "postgres",
    )
}

fn doubling_ctes() -> String {
    let ctes: Vec<String> = (1..=20)
        .map(|i| {
            format!(
                "c{i} AS (SELECT * FROM c{0} x JOIN c{0} y USING (a))",
                i - 1
            )
        })
        .collect();
    format!(
        "WITH c0 AS (SELECT 1 AS a, 2 AS b), {} SELECT * FROM c20",
        ctes.join(", ")
    )
}

#[test]
fn results_past_max_columns_are_untyped_and_exactly_max_are_typed() {
    let big = load_schema(
        &format!(
            "CREATE TABLE big ({});",
            (0..MAX_COLUMNS)
                .map(|i| format!("c{i} int"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        "postgres",
    );
    let values = |n: usize| {
        format!(
            "SELECT column1 FROM (VALUES ({})) v",
            vec!["1"; n].join(", ")
        )
    };
    let (at_limit, past_limit) = (wide_function(MAX_COLUMNS), wide_function(MAX_COLUMNS + 1));
    let cases: Vec<(&str, String, Option<&Schema>, bool, bool)> = vec![
        (
            "values at the limit",
            values(MAX_COLUMNS),
            None,
            true,
            false,
        ),
        (
            "values past the limit",
            values(MAX_COLUMNS + 1),
            None,
            false,
            false,
        ),
        (
            "function at the limit",
            "SELECT c0 FROM f()".into(),
            Some(&at_limit),
            true,
            false,
        ),
        (
            "function past the limit",
            "SELECT c0 FROM f()".into(),
            Some(&past_limit),
            false,
            false,
        ),
        (
            "one wide table",
            "SELECT c0 FROM big".into(),
            Some(&big),
            true,
            false,
        ),
        (
            "star over the one wide table",
            "SELECT * FROM big".into(),
            Some(&big),
            true,
            false,
        ),
        (
            "star over three",
            "SELECT * FROM big b0, big b1, big b2".into(),
            Some(&big),
            false,
            true,
        ),
        (
            "qualified stars over three",
            "SELECT b0.*, b1.*, b2.* FROM big b0, big b1, big b2".into(),
            Some(&big),
            false,
            true,
        ),
        (
            "stars over using joins",
            "SELECT * FROM big b0 JOIN big b1 USING (c0) JOIN big b2 USING (c0), big b3".into(),
            Some(&big),
            false,
            true,
        ),
        (
            "returning * over a wide join",
            "UPDATE big SET c0 = 1 FROM big b0, big b1 RETURNING *".into(),
            Some(&big),
            false,
            true,
        ),
        (
            "ctes doubling their width",
            doubling_ctes(),
            None,
            false,
            true,
        ),
    ];
    let message = format!("over {MAX_COLUMNS} result columns are not typed");
    for (label, sql, schema, typed, expected) in cases {
        let schema = schema.map(|schema| &**schema);
        let inferred = infer_type(&sql, "postgres", schema);
        assert_eq!(inferred.is_some(), typed, "{label}");
        let diagnostics = analyze_with_diagnostics(&sql, "postgres", schema).1;
        let reported = diagnostics.iter().any(|d| d.message == message);
        assert_eq!(reported, expected, "{label}");
    }
    assert_eq!(names(&doubling_ctes()), ["*"]);
}

#[test]
fn set_operations_unify_their_branch_types() {
    let schema = Some(load_schema(
        "CREATE TABLE a (n INTEGER, t TEXT, d DATE);\
         CREATE TABLE b (n BIGINT, t VARCHAR(5), d TIMESTAMP);\
         CREATE TABLE c (g RASTER);",
        "postgres",
    ));
    let sql_types = |sql: &str| -> Vec<Option<String>> {
        analyze_select(sql, "postgres", schema.as_deref())
            .unwrap()
            .into_iter()
            .map(|col| col.sql_type)
            .collect()
    };
    let types = |names: &[&str]| -> Vec<Option<String>> {
        names
            .iter()
            .map(|name| (!name.is_empty()).then(|| name.to_string()))
            .collect()
    };
    assert_eq!(
        sql_types("SELECT n, t, d FROM a UNION SELECT n, t, d FROM b"),
        types(&["BIGINT", "TEXT", "TIMESTAMP"])
    );
    assert_eq!(
        sql_types("SELECT NULL, $1, n FROM a INTERSECT SELECT n, t, n::REAL FROM b"),
        types(&["BIGINT", "VARCHAR(5)", "FLOAT"])
    );
    assert_eq!(
        sql_types("SELECT n, t FROM a EXCEPT (SELECT t, n FROM b UNION SELECT n, t FROM b)"),
        types(&["", ""])
    );
    assert_eq!(
        sql_types("SELECT (SELECT n FROM a UNION ALL SELECT n FROM b)"),
        types(&["BIGINT"])
    );
    assert_eq!(
        sql_types(
            "WITH RECURSIVE r AS (SELECT n FROM a UNION ALL SELECT n * 2::BIGINT FROM r) \
             SELECT n FROM r"
        ),
        types(&["BIGINT"])
    );
    assert_eq!(
        sql_types("SELECT g, ARRAY[g] FROM c UNION SELECT n, ARRAY[g] FROM a, c"),
        types(&["", "ARRAY<RASTER>"])
    );
    assert_eq!(
        sql_types("SELECT ARRAY[n], n * 1.5 FROM a UNION SELECT ARRAY[n], n FROM b"),
        types(&["ARRAY<BIGINT>", "DECIMAL"])
    );
}

#[test]
fn rarer_parse_errors_highlights_and_placeholders() {
    assert_eq!(
        parse_error("SELECT cast(a, b)", "postgres").as_deref(),
        Some("unsupported in this dialect")
    );
    for sql in [
        "UPDATE t SET (a, b) = (1, 2)",
        "WITH x AS (SELECT 1) UPDATE t SET (a, b) = (1, 2)",
        "INSERT INTO t SET (a, b) = (1, 2)",
        "INSERT INTO t (a) VALUES (1) ON DUPLICATE KEY UPDATE (a, b) = (1, 2)",
    ] {
        assert_eq!(
            parse_error(sql, "mysql").as_deref(),
            Some("unsupported in this dialect"),
            "{sql}"
        );
    }
    assert_eq!(
        parse_error(
            "INSERT INTO t SET a = 1 ON DUPLICATE KEY UPDATE b = 2",
            "mysql"
        ),
        None
    );
    assert_eq!(
        parse_error("UPDATE t SET (a, b) = (1, 2)", "postgres"),
        None
    );
    let operators: Vec<_> = sqlty_sql::highlight::highlight("SELECT a ~~~ b", "postgres", None)
        .into_iter()
        .map(|(range, _)| range)
        .collect();
    assert_eq!(operators, [0..6, 9..12]);
    assert_eq!(
        sqlty_sql::placeholders::percent_placeholders("SELECT 5 %% 2, %s"),
        vec![15..17]
    );
}

#[test]
fn sqlite_multi_word_type_names_are_joined() {
    let (schema, skipped) = load_schema_with_skipped(
        "CREATE TABLE t (a UNSIGNED BIG INT NOT NULL, \"b c\" VARYING CHARACTER(9), \
         d INTEGER PRIMARY KEY, CONSTRAINT k PRIMARY KEY (d), e)",
        "sqlite",
    );
    assert!(skipped.is_empty(), "{skipped:?}");
    let columns =
        analyze_select("SELECT a, \"b c\", d, e FROM t", "sqlite", Some(&schema)).unwrap();
    let described: Vec<_> = columns
        .iter()
        .map(|c| {
            (
                c.python_type.as_deref(),
                c.sql_type.as_deref(),
                c.nullability,
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            (Some("int"), Some("UNSIGNED_BIG_INT"), Nullability::NonNull),
            (
                Some("str"),
                Some("VARYING_CHARACTER(9)"),
                Nullability::Nullable
            ),
            (Some("int"), Some("INT"), Nullability::NonNull),
            (None, Some(""), Nullability::Nullable),
        ]
    );
    let (schema, skipped) = load_schema_with_skipped("CREATE TABLE t (a INT NOT NULL)", "sqlite");
    assert!(skipped.is_empty());
    assert_eq!(
        infer_type("SELECT a FROM t", "sqlite", Some(&schema)).as_deref(),
        Some("tuple[int]")
    );
}

#[test]
fn the_type_mapping_starts_over_past_its_size() {
    for n in 0..=4096 {
        analyze_select(&format!("SELECT 1::VARCHAR({n})"), "postgres", None);
    }
    let columns = analyze_select("SELECT 1::VARCHAR(1)", "postgres", None).unwrap();
    assert_eq!(columns[0].python_type.as_deref(), Some("str"));
}

#[test]
fn rarer_text_names_and_items() {
    let names = |sql: &str, dialect: &str| -> Option<Vec<String>> {
        analyze_select(sql, dialect, None)
            .map(|columns| columns.into_iter().map(|c| c.name).collect())
    };
    let some = |names: &[&str]| Some(names.iter().map(ToString::to_string).collect::<Vec<_>>());
    assert_eq!(names("SELECT (T.Id)", "sqlite"), some(&["Id"]));
    assert_eq!(names("SELECT _utf8mb4'x'", "mysql"), some(&["x"]));
    assert_eq!(
        names("SELECT DISTINCT a IS DISTINCT FROM b, c FROM t", "mysql"),
        some(&["a IS DISTINCT FROM b", "c"])
    );
    assert_eq!(
        names("SELECT a, (b + 1) FROM t", "mysql"),
        some(&["a", "(b + 1)"])
    );
}

#[test]
fn only_a_table_has_an_unquoted_reference() {
    let schema = load_schema(
        "CREATE TABLE t (id INT NOT NULL); CREATE TABLE u (n INT)",
        "postgres",
    );
    assert_eq!(
        expand_star("SELECT * FROM public.t, u", "postgres", Some(&schema)).as_deref(),
        Some("SELECT t.id::INT, u.n::INT FROM public.t, u")
    );
    assert_eq!(
        expand_star("SELECT * FROM t, (SELECT 1) s", "postgres", Some(&schema)),
        None
    );
}

#[test]
fn reads_of_a_deprecated_column_are_reported_writes_are_not() {
    let types = [
        deprecated_type("a.n", Some("id"), Some("2027-01-01")),
        deprecated_type("public.b.t", None, None),
    ];
    let overrides = TypeOverrides::new(&types, "postgres").unwrap();
    let schema = "CREATE TABLE a (id INT, n INT, g RASTER); CREATE TABLE b (id INT, t TEXT);";
    let (schema, _) = load_schema_with_overrides(schema, "postgres", overrides);
    let found = |sql: &str| -> Vec<(String, Option<String>)> {
        analyze_with_diagnostics(sql, "postgres", Some(&schema))
            .1
            .into_iter()
            .map(|found| (found.message, found.table))
            .collect()
    };
    let n = "`a.n` is deprecated: read `id` instead, it is removed after 2027-01-01";
    assert_eq!(
        found("SELECT n FROM a"),
        [(n.to_string(), Some("a".into()))]
    );
    assert_eq!(
        found("SELECT b.t, g FROM a JOIN b USING (id) WHERE n > 0"),
        [
            (n.to_string(), Some("a".into())),
            ("`b.t` is deprecated".to_string(), Some("b".into())),
            (
                "column `a.g` has type `RASTER`, which has no Python type".to_string(),
                None
            ),
        ]
    );
    assert_eq!(found("UPDATE a SET n = 1 WHERE id = 1 RETURNING id"), []);
    assert_eq!(found("INSERT INTO b (id, t) VALUES (1, 'x')"), []);
    assert!(!TypeOverrides::new(&types, "postgres").unwrap().is_empty());
}

#[test]
fn tenant_scope_reports_statements_that_do_not_pin_the_tenant_key() {
    let schema = "CREATE TABLE orgs (id SERIAL PRIMARY KEY, parent_id INT REFERENCES orgs, name TEXT);
        CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INT NOT NULL REFERENCES orgs, name TEXT);
        CREATE TABLE invoices (id SERIAL PRIMARY KEY, org_id INT NOT NULL REFERENCES orgs, project_id INT, name TEXT);
        CREATE TABLE audit_log (id SERIAL PRIMARY KEY, org_id INT REFERENCES orgs);
        CREATE TABLE events (id SERIAL PRIMARY KEY, org INT NOT NULL);
        CREATE TABLE transfers (id SERIAL PRIMARY KEY, a INT REFERENCES orgs, b INT REFERENCES orgs);
        CREATE TABLE secrets (id SERIAL PRIMARY KEY, org_id INT REFERENCES orgs);
        CREATE TABLE tags (id SERIAL PRIMARY KEY, name TEXT);
        ALTER TABLE secrets ENABLE ROW LEVEL SECURITY;
        ALTER TABLE secrets FORCE ROW LEVEL SECURITY;
        CREATE POLICY tenant ON secrets USING (org_id = current_setting('app.org_id')::int);
        CREATE TABLE regions (id INT, region TEXT, PRIMARY KEY (id, region));
        CREATE TABLE sites (id INT, org_id INT, region TEXT, FOREIGN KEY (org_id, region) REFERENCES regions);
        CREATE VIEW names AS SELECT name FROM projects;";
    let load = |table: &str| {
        let types = [tenancy_type(
            table,
            &["audit_log.org_id"],
            &["public.events.org"],
            &[],
        )];
        let overrides = TypeOverrides::new(&types, "postgres").unwrap();
        assert!(!overrides.is_empty());
        load_schema_with_overrides(schema, "postgres", overrides).0
    };
    let (orgs, regions) = (load("public.orgs"), load("regions"));
    let found = |sql: &str, schema: &Schema| -> Vec<String> {
        analyze_with_diagnostics(sql, "postgres", Some(schema))
            .1
            .into_iter()
            .filter(|found| found.rule == sqlty_sql::diagnostics::Rule::TenantScope)
            .map(|found| found.message)
            .collect()
    };
    let read = |table: &str, column: &str| {
        vec![format!(
            "`{table}` is read without `{table}.{column} = <parameter>`"
        )]
    };
    let merged = |table: &str, column: &str| {
        vec![format!(
            "`{table}` is merged into without `{table}.{column} = <parameter>`"
        )]
    };
    for sql in [
        "SELECT name FROM projects WHERE org_id = %s",
        "SELECT name FROM projects WHERE org_id IN ($1, $2)",
        "SELECT name FROM projects WHERE org_id = ANY($1)",
        "SELECT name FROM projects WHERE $1::INT = org_id",
        "SELECT name FROM projects WHERE org_id IS NOT DISTINCT FROM $1",
        "SELECT p.name FROM orgs o JOIN projects p ON p.org_id = o.id WHERE o.id = $1",
        "SELECT p.name FROM orgs o, projects p WHERE p.org_id = o.id AND o.id = $1",
        "SELECT i.id FROM invoices i JOIN projects p USING (org_id) WHERE p.org_id = $1",
        "SELECT i.id FROM projects p LEFT JOIN invoices i ON i.org_id = p.org_id WHERE p.org_id = $1",
        "SELECT i.id FROM (projects p JOIN invoices i ON i.org_id = p.org_id) WHERE p.org_id = $1",
        "SELECT p.id FROM invoices i RIGHT JOIN projects p ON i.org_id = p.org_id WHERE p.org_id = $1",
        "SELECT p.id FROM projects p WHERE p.org_id = $1 AND EXISTS (SELECT 1 FROM invoices i WHERE i.org_id = p.org_id)",
        "SELECT id FROM audit_log",
        "SELECT id FROM secrets",
        "SELECT id FROM events WHERE org = $1",
        "SELECT id FROM transfers WHERE b = $1",
        "SELECT name FROM names",
        "SELECT x FROM generate_series(1, 2) x",
        "WITH projects AS (SELECT 1 AS id) SELECT id FROM projects",
        "UPDATE projects SET name = $1, org_id = $2 WHERE org_id = $3",
        "DELETE FROM invoices USING projects p WHERE invoices.org_id = p.org_id AND p.org_id = $1",
        "INSERT INTO projects (org_id, name) VALUES ($1, $2)",
        "INSERT INTO projects VALUES (DEFAULT, $1, $2)",
        "INSERT INTO orgs (name) VALUES ($1)",
        "INSERT INTO invoices (org_id, project_id) SELECT org_id, id FROM projects WHERE org_id = $1",
        "INSERT INTO projects (id, org_id) VALUES ($1, $2) ON CONFLICT (id) DO UPDATE SET org_id = EXCLUDED.org_id",
        "INSERT INTO projects (id, org_id) VALUES ($1, $2) ON CONFLICT (id) DO UPDATE SET name = 'x', (org_id) = (1)",
        "INSERT INTO projects (id, org_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        "UPDATE (SELECT 1) d SET x = 1",
        "UPDATE tags SET name = $1",
        "SELECT i.id FROM projects p LEFT JOIN invoices i ON i.org_id = $1 WHERE p.org_id = $1",
        "SELECT i.id FROM projects p LEFT JOIN invoices i ON p.org_id = $1 AND i.org_id = $1 WHERE p.org_id = $1",
        "SELECT p.id FROM projects p JOIN invoices i USING (org_id) JOIN audit_log a USING (id) WHERE p.org_id = $1",
        "SELECT p.id FROM projects p JOIN invoices i USING (name) WHERE p.org_id = $1 AND i.org_id = $1",
        "SELECT name FROM projects p WHERE org_id = $1 AND p.org_id = (SELECT 1)",
        "SELECT p.id FROM projects p JOIN invoices i USING (nothing) WHERE p.org_id = $1 AND i.org_id = $1",
        "SELECT a.id FROM projects a JOIN projects b ON b.org_id = a.org_id JOIN projects c ON c.org_id = b.org_id AND c.org_id = a.org_id WHERE a.org_id = $1",
        "INSERT INTO audit_log (org_id) VALUES (1)",
        "INSERT INTO names (name) VALUES ($1)",
        "MERGE INTO projects p USING invoices i ON p.org_id = i.org_id AND i.org_id = $1 WHEN MATCHED THEN DELETE",
        "SELECT i.id FROM projects p JOIN (invoices i JOIN audit_log a ON a.id = i.id) ON i.org_id = p.org_id WHERE p.org_id = $1",
        "SELECT p.id FROM projects p JOIN invoices i ON true WHERE p.org_id = $1 AND i.org_id = p.org_id",
        "SELECT p.id FROM projects p NATURAL JOIN invoices i WHERE p.org_id = $1 AND i.org_id = $1",
        "SELECT p.id FROM projects p JOIN LATERAL (SELECT 1 AS one) l ON true WHERE p.org_id = $1",
        "SELECT p.id FROM projects p JOIN invoices i USING (id) WHERE p.org_id = $1 AND i.org_id = $1",
        "SELECT p.id FROM projects p, (SELECT 1 AS id) d WHERE p.org_id = $1",
        "UPDATE ONLY projects SET name = $1 WHERE org_id = $2",
        "DELETE FROM projects WHERE org_id = $1",
        "SELECT name FROM projects WHERE org_id = $1 AND name = $2 OR id = $3 AND org_id = $1 AND false",
        "WITH p AS (SELECT name, org_id FROM projects) SELECT name FROM p WHERE org_id = $1",
        "WITH p AS (SELECT name FROM projects WHERE org_id = $1) SELECT name FROM p",
        "SELECT d.name FROM (SELECT * FROM projects) d WHERE d.org_id = $1",
        "SELECT d.name FROM (SELECT p.* FROM projects p) d WHERE d.org_id = $1",
        "WITH p (n, t) AS (SELECT name, org_id FROM projects) SELECT n FROM p WHERE t = $1",
        "WITH a AS (SELECT name, org_id FROM projects), b AS (SELECT name, org_id FROM a) SELECT name FROM b WHERE org_id = $1",
        "WITH u AS (SELECT id, org_id FROM projects UNION ALL (SELECT id, org_id FROM invoices)) SELECT id FROM u WHERE org_id = $1",
        "WITH p AS (SELECT id, org_id FROM projects WHERE org_id = $1) SELECT i.id FROM invoices i JOIN p ON p.org_id = i.org_id",
        "SELECT n FROM (SELECT org_id, count(*)::INT AS n FROM projects GROUP BY org_id) c WHERE c.org_id = $1",
        "WITH p AS (SELECT i.id, p.org_id FROM projects p JOIN invoices i ON i.org_id = p.org_id) SELECT id FROM p WHERE org_id = $1",
        "WITH p AS (SELECT id, org_id FROM projects) SELECT i.id FROM invoices i WHERE i.org_id = $1 AND EXISTS (SELECT 1 FROM p WHERE p.org_id = i.org_id)",
        "WITH p AS (SELECT id, org_id FROM projects) UPDATE invoices SET project_id = p.id FROM p WHERE p.org_id = invoices.org_id AND invoices.org_id = $1",
        "WITH p AS (SELECT id, org_id FROM projects) DELETE FROM invoices WHERE org_id = $1 AND project_id IN (SELECT id FROM p WHERE org_id = $1)",
        "WITH t AS (SELECT 1 AS x, 2 AS x) SELECT 1 FROM t",
        "SELECT g FROM (SELECT x AS g FROM generate_series(1, 2) x) d",
        "SELECT x FROM (VALUES (1)) v (x)",
        "WITH p AS (SELECT name, org_id FROM projects) SELECT name FROM p WHERE org_id = $1 AND EXISTS (WITH p AS (SELECT 1 AS one) SELECT one FROM p)",
        "CREATE TABLE copy (id INT)",
    ] {
        let expected: Vec<String> = match sql {
            s if s.ends_with("false") => read("projects", "org_id"),
            _ => Vec::new(),
        };
        assert_eq!(found(sql, &orgs), expected, "{sql}");
    }
    for (sql, expected) in [
        ("SELECT name FROM orgs", read("orgs", "id")),
        ("SELECT name FROM orgs WHERE parent_id = $1", read("orgs", "id")),
        ("SELECT name FROM projects WHERE org_id = 1", read("projects", "org_id")),
        ("SELECT name FROM projects WHERE org_id > $1", read("projects", "org_id")),
        ("SELECT name FROM projects WHERE org_id IN ($1, 2)", read("projects", "org_id")),
        ("SELECT name FROM projects WHERE org_id NOT IN ($1)", read("projects", "org_id")),
        ("SELECT name FROM projects WHERE org_id <> ALL($1)", read("projects", "org_id")),
        ("SELECT name FROM projects WHERE org_id = name", read("projects", "org_id")),
        ("INSERT INTO projects (org_id) TABLE projects", read("projects", "org_id")),
        ("SELECT name FROM projects WHERE lower(name) = $1", read("projects", "org_id")),
        ("SELECT name FROM projects WHERE org_id = $1 OR id = $2", read("projects", "org_id")),
        (
            "SELECT i.id FROM projects p LEFT JOIN invoices i ON i.org_id = p.org_id AND i.org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "SELECT i.id FROM projects p FULL JOIN invoices i ON i.org_id = p.org_id WHERE p.org_id = $1",
            read("invoices", "org_id"),
        ),
        (
            "SELECT i.id FROM projects p RIGHT JOIN invoices i ON i.org_id = p.org_id AND p.org_id = $1",
            read("invoices", "org_id"),
        ),
        (
            "SELECT p.id FROM projects p WHERE p.org_id = $1 AND p.id IN (SELECT project_id FROM invoices i WHERE i.project_id = p.id)",
            read("invoices", "org_id"),
        ),
        (
            "SELECT id FROM transfers",
            vec!["`transfers` is read without `transfers.a = <parameter>` or `transfers.b = <parameter>`".into()],
        ),
        (
            "UPDATE projects SET name = $1 WHERE id = $2",
            vec!["`projects` is updated without `projects.org_id = <parameter>`".into()],
        ),
        (
            "UPDATE projects SET org_id = 2 WHERE org_id = $1",
            vec!["UPDATE of `projects` does not set `org_id` from a parameter".into()],
        ),
        (
            "UPDATE invoices SET project_id = p.id FROM projects p WHERE invoices.org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "DELETE FROM events WHERE id < $1",
            vec!["`events` is deleted from without `events.org = <parameter>`".into()],
        ),
        (
            "INSERT INTO projects (org_id, name) VALUES ($1, $2), (2, $3)",
            vec!["INSERT into `projects` does not set `org_id` from a parameter".into()],
        ),
        (
            "INSERT INTO projects (name) VALUES ($1)",
            vec!["INSERT into `projects` does not set `org_id` from a parameter".into()],
        ),
        (
            "INSERT INTO invoices (org_id, project_id) SELECT 1, id FROM projects WHERE org_id = $1",
            vec!["INSERT into `invoices` does not set `org_id` from a parameter".into()],
        ),
        (
            "INSERT INTO projects (id, org_id) VALUES ($1, $2) ON CONFLICT (id) DO UPDATE SET org_id = 1",
            vec!["UPDATE of `projects` does not set `org_id` from a parameter".into()],
        ),
        ("WITH p AS (SELECT name, org_id FROM projects) SELECT name FROM p", read("projects", "org_id")),
        (
            "WITH p AS (SELECT name, id FROM projects) SELECT p.name FROM p JOIN invoices i ON i.project_id = p.id WHERE i.org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "WITH u AS (SELECT id, org_id FROM projects UNION ALL SELECT id, 1 FROM invoices) SELECT id FROM u WHERE org_id = $1",
            read("invoices", "org_id"),
        ),
        (
            "WITH u AS (SELECT id, org_id FROM projects UNION ALL SELECT id FROM invoices) SELECT id FROM u WHERE org_id = $1",
            [read("invoices", "org_id"), read("projects", "org_id")].concat(),
        ),
        (
            "WITH x AS (SELECT p.name, p.org_id, i.org_id FROM projects p, invoices i WHERE p.org_id = $1) SELECT name FROM x",
            read("invoices", "org_id"),
        ),
        (
            "WITH RECURSIVE r AS (SELECT id, org_id FROM projects UNION ALL SELECT id, org_id FROM r) SELECT id FROM r WHERE org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "SELECT name FROM (SELECT name, org_id, row_number() OVER () AS n FROM projects) r WHERE r.org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "WITH p AS (SELECT name, org_id FROM projects LIMIT 10) SELECT name FROM p WHERE org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "SELECT n FROM (SELECT max(org_id) AS org_id, count(*)::INT AS n FROM projects GROUP BY name) c WHERE c.org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "SELECT n FROM (SELECT org_id, count(*)::INT AS n FROM projects GROUP BY ALL) c WHERE c.org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "SELECT name FROM (SELECT DISTINCT ON (name) name, org_id FROM projects) d WHERE d.org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "SELECT name FROM (SELECT * FROM projects JOIN invoices USING (id)) d WHERE d.org_id = $1",
            [read("projects", "org_id"), read("invoices", "org_id")].concat(),
        ),
        (
            "SELECT name FROM (SELECT d.* FROM (SELECT name, org_id, row_number() OVER () AS n FROM projects) d) e WHERE e.org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "SELECT name FROM (SELECT (p).* FROM projects p) d WHERE d.org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "SELECT name FROM (SELECT name, org_id FROM projects) WHERE org_id = $1",
            read("projects", "org_id"),
        ),
        (
            "WITH p AS (SELECT id, org_id FROM projects) MERGE INTO invoices i USING p ON i.project_id = p.id WHEN MATCHED THEN DELETE",
            [merged("invoices", "org_id"), read("projects", "org_id")].concat(),
        ),
        (
            "MERGE INTO invoices i USING (SELECT id, org_id FROM projects) p ON i.project_id = p.id WHEN MATCHED THEN DELETE",
            [merged("invoices", "org_id"), read("projects", "org_id")].concat(),
        ),
    ] {
        assert_eq!(found(sql, &orgs), expected, "{sql}");
    }
    let pinned = "MERGE INTO invoices i USING (SELECT id, org_id FROM projects WHERE org_id = $1) p ON i.org_id = p.org_id AND i.project_id = p.id";
    let projects = "MERGE INTO invoices i USING projects p ON i.org_id = p.org_id AND i.project_id = p.id AND p.org_id = $1";
    let inserted = "INSERT into `invoices` does not set `org_id` from a parameter";
    let moved = "UPDATE of `invoices` does not set `org_id` from a parameter";
    for (sql, expected) in [
        (
            format!("{pinned} WHEN MATCHED THEN UPDATE SET name = $2 WHEN NOT MATCHED THEN INSERT (org_id, project_id) VALUES (p.org_id, p.id)"),
            Vec::new(),
        ),
        (
            format!("{pinned} WHEN NOT MATCHED THEN INSERT (org_id, project_id) VALUES ($2, id)"),
            Vec::new(),
        ),
        (
            format!("{pinned} WHEN NOT MATCHED THEN INSERT (org_id, project_id) VALUES (1, p.id)"),
            vec![inserted.to_string()],
        ),
        (
            format!("{pinned} WHEN NOT MATCHED BY SOURCE THEN DELETE"),
            merged("invoices", "org_id"),
        ),
        (
            format!("{projects} WHEN NOT MATCHED THEN DO NOTHING"),
            Vec::new(),
        ),
        (
            format!("{projects} WHEN NOT MATCHED THEN INSERT (org_id, project_id) VALUES ($2, $3) WHEN NOT MATCHED BY SOURCE THEN DELETE"),
            [merged("invoices", "org_id"), read("projects", "org_id")].concat(),
        ),
        (
            format!("{projects} WHEN MATCHED THEN UPDATE SET org_id = p.org_id"),
            Vec::new(),
        ),
        (
            format!("{projects} WHEN MATCHED THEN UPDATE SET org_id = p.id"),
            vec![moved.to_string()],
        ),
        (
            "MERGE INTO orgs o USING (SELECT $1::TEXT AS name) n ON o.name = n.name AND o.id = $2 WHEN NOT MATCHED THEN INSERT (name) VALUES (n.name)".to_string(),
            Vec::new(),
        ),
        (
            "MERGE INTO tags t USING (SELECT $1::TEXT AS name) n ON t.name = n.name WHEN NOT MATCHED THEN INSERT (name) VALUES (n.name)".to_string(),
            Vec::new(),
        ),
        (
            "MERGE INTO (SELECT 1 AS id) t USING tags n ON t.id = n.id WHEN MATCHED THEN DELETE".to_string(),
            Vec::new(),
        ),
    ] {
        assert_eq!(found(&sql, &orgs), expected, "{sql}");
    }
    let both =
        "`sites` is read without `sites.org_id = <parameter>` and `sites.region = <parameter>`";
    assert_eq!(
        found("SELECT id FROM sites WHERE region = $1", &regions),
        [both]
    );
    assert_eq!(
        found(
            "SELECT id FROM sites WHERE org_id = $1 AND region = $2",
            &regions
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        found(
            "WITH s AS (SELECT id, org_id FROM sites WHERE region = $1) SELECT id FROM s WHERE org_id = $2",
            &regions
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        found(
            "SELECT name FROM projects",
            &load_schema(schema, "postgres")
        ),
        Vec::<String>::new()
    );
}

#[test]
fn tenant_scope_reports_a_view_where_its_key_can_be_pinned() {
    let sql = "CREATE TABLE orgs (id SERIAL PRIMARY KEY);
        CREATE TABLE projects (org_id INT NOT NULL REFERENCES orgs, name TEXT);
        CREATE TABLE sites (org_id INT NOT NULL REFERENCES orgs, name TEXT);
        CREATE VIEW nested AS SELECT tenant FROM renamed;
        CREATE VIEW renamed (label, tenant) AS SELECT name, org_id FROM projects;
        CREATE VIEW united AS SELECT org_id FROM projects UNION ALL SELECT org_id FROM sites;
        CREATE VIEW names AS SELECT name FROM projects;
        CREATE VIEW newest AS SELECT org_id FROM projects LIMIT 1;
        CREATE VIEW mine AS SELECT name FROM projects WHERE org_id = current_setting('app.org')::int;
        CREATE MATERIALIZED VIEW stored AS SELECT name FROM projects WHERE org_id = current_setting('app.org')::int;
        CREATE MATERIALIZED VIEW stored_mine AS SELECT name FROM mine;
        CREATE TABLE late (name TEXT);
        CREATE VIEW starred AS SELECT * FROM late;
        ALTER TABLE late ADD COLUMN org_id INT REFERENCES orgs;
        CREATE TABLE old (org_id INT REFERENCES orgs, name TEXT);
        CREATE VIEW kept AS SELECT name FROM old;
        ALTER TABLE old RENAME COLUMN name TO title;
        CREATE TABLE copied AS SELECT name FROM projects;
        CREATE VIEW written AS INSERT INTO projects VALUES (1, 'a');
        CREATE VIEW listed AS TABLE projects;
        CREATE VIEW altered AS SELECT org_id FROM projects;
        ALTER VIEW altered RENAME COLUMN org_id TO tenant;
        CREATE VIEW looped AS SELECT 1 AS org_id;
        CREATE VIEW looping AS SELECT org_id FROM looped;
        CREATE OR REPLACE VIEW looped AS SELECT org_id FROM looping;";
    let types = [tenancy_type("orgs", &[], &[], &[])];
    let overrides = TypeOverrides::new(&types, "postgres").unwrap();
    let (schema, _) = load_schema_with_overrides(sql, "postgres", overrides);
    let views: Vec<(&str, &str)> = (schema.tenant_views().iter())
        .map(|found| (sql.get(found.span.clone()).unwrap(), found.message.as_str()))
        .map(|(view, message)| (view.split(" AS ").next().unwrap(), message))
        .collect();
    assert_eq!(
        views,
        [
            ("CREATE VIEW names", "view `names` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"),
            ("CREATE VIEW newest", "view `newest` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"),
            ("CREATE MATERIALIZED VIEW stored", "view `stored` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"),
            ("CREATE MATERIALIZED VIEW stored_mine", "view `stored_mine` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"),
            ("CREATE VIEW starred", "view `starred` reads every tenant's `late`, and no query can pin `late.org_id` through it"),
        ]
    );
    let found = |sql: &str| -> Vec<String> {
        let (_, found) = analyze_with_diagnostics(sql, "postgres", Some(&schema));
        (found.into_iter())
            .filter(|found| found.rule == sqlty_sql::diagnostics::Rule::TenantScope)
            .map(|found| found.message)
            .collect()
    };
    let through = |verb: &str, view: &str, column: &str| {
        [format!(
            "`projects` is {verb} through `{view}` without `{view}.{column} = <parameter>`"
        )]
    };
    assert_eq!(
        found("SELECT 1 FROM renamed r"),
        through("read", "renamed", "tenant")
    );
    assert_eq!(
        found("SELECT 1 FROM nested"),
        through("read", "nested", "tenant")
    );
    assert_eq!(
        found("SELECT 1 FROM united"),
        through("read", "united", "org_id")
    );
    assert_eq!(
        found("DELETE FROM renamed WHERE label = $1"),
        through("deleted from", "renamed", "tenant")
    );
    for sql in [
        "SELECT 1 FROM renamed r WHERE r.tenant = $1",
        "SELECT 1 FROM names",
        "SELECT 1 FROM mine",
        "SELECT 1 FROM looping",
        "SELECT 1 FROM altered",
        "SELECT 1 FROM projects WHERE org_id IN (current_setting('app.org')::int)",
        "WITH renamed AS (SELECT 1) SELECT 1 FROM renamed",
    ] {
        assert_eq!(found(sql), [""; 0], "{sql}");
    }
}

#[test]
fn tenant_scope_reads_row_level_security_policies() {
    let rls = |name: &str, policies: &str| {
        format!(
            "CREATE TABLE {name} (id INT PRIMARY KEY, org_id INT, owner TEXT);
            ALTER TABLE {name} ENABLE ROW LEVEL SECURITY;
            ALTER TABLE {name} FORCE ROW LEVEL SECURITY;
            {policies}"
        )
    };
    let tenant = "current_setting('app.org_id')::int";
    let schema = [
        rls("per_command", &format!(
            "CREATE POLICY s ON per_command FOR SELECT USING (org_id = {tenant});
            CREATE POLICY i ON per_command FOR INSERT WITH CHECK ({tenant} = org_id);
            CREATE POLICY u ON per_command FOR UPDATE USING (org_id = {tenant}) WITH CHECK (org_id = {tenant});
            CREATE POLICY d ON per_command FOR DELETE USING ((org_id) = ({tenant}));"
        )),
        rls("no_delete", &format!("CREATE POLICY s ON no_delete FOR SELECT USING (org_id = {tenant});")),
        rls("loose_update", &format!(
            "CREATE POLICY a ON loose_update USING (org_id = {tenant});
            CREATE POLICY u ON loose_update FOR UPDATE USING (org_id = {tenant}) WITH CHECK (true);"
        )),
        rls("for_admins", &format!(
            "CREATE POLICY a ON for_admins USING (true);
            CREATE POLICY r ON for_admins AS RESTRICTIVE TO admin USING (org_id = {tenant});"
        )),
        rls("users", "CREATE POLICY a ON users AS PERMISSIVE TO PUBLIC USING (owner = session_user AND id > 0 AND owner::text = current_user);"),
        rls("renamed", &format!(
            "CREATE POLICY a ON renamed USING (org_id = {tenant});
            ALTER POLICY a ON renamed RENAME TO b;
            ALTER POLICY b ON renamed TO admin;
            ALTER POLICY missing ON renamed USING (true);
            DROP POLICY a ON renamed;"
        )),
        rls("restored", &format!(
            "CREATE POLICY a ON restored TO admin USING (org_id = {tenant});
            ALTER POLICY a ON restored TO public;"
        )),
        rls("dropped", &format!(
            "CREATE POLICY a ON dropped USING (org_id = {tenant});
            CREATE POLICY b ON dropped USING (true);
            DROP POLICY a ON dropped;"
        )),
        rls("unforced", &format!(
            "CREATE POLICY a ON unforced USING (org_id = {tenant});
            ALTER TABLE unforced NO FORCE ROW LEVEL SECURITY;"
        )),
        rls("lost_column", &format!(
            "CREATE POLICY a ON lost_column USING (org_id = {tenant});
            CREATE POLICY b ON lost_column USING (owner = (SELECT 1, 2));
            CREATE POLICY c ON lost_column USING (owner = (SELECT current_user UNION SELECT 'x'));
            CREATE POLICY d ON lost_column USING (owner = lower('x') OR id = id);
            ALTER TABLE lost_column DROP COLUMN org_id;"
        )),
        rls("supabase", "CREATE POLICY a ON supabase USING (owner = (SELECT auth.uid()) AND org_id = (SELECT 1) AND id = 'x' AND org_id = (VALUES (1)));
            ALTER TABLE supabase RENAME COLUMN owner TO user_id;
            ALTER TABLE supabase RENAME COLUMN id TO key;"),
        rls("unread", &format!(
            "CREATE POLICY a ON unread USING (org_id = {tenant});
            CREATE POLICY b ON unread USING (id = ANY (SELECT 1 WINDOW w AS ()));"
        )),
        rls("unread_alter", &format!(
            "CREATE POLICY a ON unread_alter USING (unread_alter.org_id = {tenant});
            ALTER POLICY a ON unread_alter USING (id = ANY (SELECT 1 WINDOW w AS ()));"
        )),
        rls("quoted", &format!(
            "CREATE POLICY a ON quoted USING (quoted.org_id = {tenant} AND owner = (SELECT auth.uid() AS uid));
            ALTER TABLE quoted RENAME COLUMN org_id TO \"OrgId\";
            ALTER TABLE quoted NO FORCE ROW LEVEL SECURITY;"
        )),
        rls("narrowed", &format!(
            "CREATE POLICY a ON narrowed USING (true) WITH CHECK (true);
            CREATE POLICY r ON narrowed AS RESTRICTIVE USING (org_id = {tenant});
            CREATE POLICY d ON narrowed FOR DELETE USING (true);"
        )),
        rls("checked_open", &format!(
            "CREATE POLICY a ON checked_open USING (true) WITH CHECK (true);
            CREATE POLICY d ON checked_open FOR DELETE USING (true);
            CREATE POLICY i ON checked_open FOR INSERT WITH CHECK (org_id = {tenant});"
        )),
        "CREATE TABLE soft (id INT, owner TEXT);
            CREATE POLICY a ON soft USING (owner = auth.uid()::text);".to_string(),
    ]
    .join("\n");
    let types = [tenancy_type("", &[], &["dropped.org_id"], &["Auth.UID"])];
    let overrides = TypeOverrides::new(&types, "postgres").unwrap();
    let sql = schema;
    let (schema, _) = load_schema_with_overrides(&sql, "postgres", overrides);
    let policies: Vec<(String, String)> = schema
        .tenant_policies()
        .into_iter()
        .map(|found| {
            let words: Vec<&str> = sql[found.span].split_whitespace().take(5).collect();
            (found.message, words.join(" "))
        })
        .collect();
    let gap =
        |policy: &str, table: &str, what: &str| format!("policy `{policy}` on `{table}` {what}");
    let check = "; compare it to the session in WITH CHECK";
    let filter = "; compare it to the session in USING";
    assert_eq!(
        policies,
        [
            (gap("u", "loose_update", &format!("does not check `org_id` on UPDATE{check}")), "CREATE POLICY u ON loose_update"),
            (gap("a", "for_admins", &format!("does not filter SELECT, UPDATE, DELETE or check INSERT by `org_id`{filter}")), "CREATE POLICY a ON for_admins"),
            (gap("b", "dropped", &format!("does not filter SELECT, UPDATE, DELETE or check INSERT by `org_id`{filter}")), "CREATE POLICY b ON dropped"),
            ("`unforced` has row-level security without `FORCE ROW LEVEL SECURITY`, so its owner sees every tenant".to_string(), "ALTER TABLE unforced NO FORCE"),
            ("sqlty can't read this policy on `unread`, so it counts as letting every tenant's rows through".to_string(), "CREATE POLICY b ON unread"),
            ("sqlty can't read this policy on `unread_alter`, so it counts as letting every tenant's rows through".to_string(), "ALTER POLICY a ON unread_alter"),
            ("`quoted` has row-level security without `FORCE ROW LEVEL SECURITY`, so its owner sees every tenant".to_string(), "ALTER TABLE quoted NO FORCE"),
            (gap("a", "checked_open", "does not filter SELECT, UPDATE, DELETE or check INSERT by `org_id`; compare it to the session in USING and WITH CHECK"), "CREATE POLICY a ON checked_open"),
            (gap("d", "checked_open", &format!("does not filter DELETE by `org_id`{filter}")), "CREATE POLICY d ON checked_open"),
        ]
        .map(|(message, at)| (message, at.to_string()))
    );
    let found = |sql: &str| -> Vec<String> {
        analyze_with_diagnostics(sql, "postgres", Some(&schema))
            .1
            .into_iter()
            .filter(|found| found.rule == sqlty_sql::diagnostics::Rule::TenantScope)
            .map(|found| found.message)
            .collect()
    };
    let read = |table: &str, column: &str| {
        vec![format!(
            "`{table}` is read without `{table}.{column} = <parameter>`"
        )]
    };
    assert_eq!(found("SELECT id FROM per_command"), Vec::<String>::new());
    assert_eq!(found("SELECT id FROM no_delete"), Vec::<String>::new());
    assert_eq!(found("SELECT id FROM restored"), Vec::<String>::new());
    assert_eq!(found("SELECT id FROM lost_column"), Vec::<String>::new());
    assert_eq!(
        found("SELECT id FROM loose_update"),
        read("loose_update", "org_id")
    );
    assert_eq!(
        found("SELECT id FROM for_admins"),
        read("for_admins", "org_id")
    );
    assert_eq!(found("SELECT id FROM renamed"), Vec::<String>::new());
    assert_eq!(found("SELECT id FROM dropped"), read("dropped", "org_id"));
    assert_eq!(found("SELECT id FROM unforced"), read("unforced", "org_id"));
    assert_eq!(found("SELECT id FROM users"), Vec::<String>::new());
    assert_eq!(found("DELETE FROM users"), Vec::<String>::new());
    assert_eq!(found("SELECT key FROM supabase"), Vec::<String>::new());
    assert_eq!(found("SELECT id FROM soft"), read("soft", "owner"));
    assert_eq!(found("SELECT id FROM unread"), read("unread", "org_id"));
    assert_eq!(
        found("SELECT id FROM unread_alter"),
        read("unread_alter", "org_id")
    );
    assert_eq!(
        found("SELECT id FROM quoted"),
        ["`quoted` is read without `quoted.OrgId = <parameter>` or `quoted.owner = <parameter>`"]
    );
}

#[test]
fn tenant_scope_reads_mysql_joins_and_assignments() {
    let types = [tenancy_type("orgs", &[], &[], &[])];
    let overrides = TypeOverrides::new(&types, "mysql").unwrap();
    let schema = "CREATE TABLE orgs (id INT PRIMARY KEY);
        CREATE TABLE projects (id INT PRIMARY KEY, org_id INT NOT NULL, FOREIGN KEY (org_id) REFERENCES orgs (id));
        CREATE TABLE invoices (id INT PRIMARY KEY, org_id INT NOT NULL, FOREIGN KEY (org_id) REFERENCES orgs (id));";
    let (schema, _) = load_schema_with_overrides(schema, "mysql", overrides);
    let found = |sql: &str| -> Vec<String> {
        analyze_with_diagnostics(sql, "mysql", Some(&schema))
            .1
            .into_iter()
            .filter(|found| found.rule == sqlty_sql::diagnostics::Rule::TenantScope)
            .map(|found| found.message)
            .collect()
    };
    assert_eq!(
        found("SELECT i.id FROM projects p STRAIGHT_JOIN invoices i ON i.org_id = p.org_id WHERE p.org_id = ?"),
        Vec::<String>::new()
    );
    assert_eq!(
        found("INSERT INTO projects SET id = ?, org_id = ?"),
        Vec::<String>::new()
    );
    assert_eq!(
        found("INSERT INTO FUNCTION remote('x') VALUES (1)"),
        Vec::<String>::new()
    );
    assert_eq!(
        found("INSERT INTO projects SET id = ?, org_id = 1"),
        ["INSERT into `projects` does not set `org_id` from a parameter"]
    );
    assert_eq!(
        found("UPDATE projects p JOIN invoices i ON i.org_id = p.org_id SET p.id = ? WHERE p.org_id = ?"),
        Vec::<String>::new()
    );
}

#[test]
fn policies_that_open_a_table_or_trust_user_metadata_are_risks() {
    let sql = "CREATE TABLE t (id INT, owner TEXT);
        CREATE POLICY open ON t USING ((true));
        CREATE POLICY fine ON t USING (owner = current_user);
        CREATE POLICY one ON t FOR INSERT WITH CHECK (1 = 1);
        CREATE POLICY nulls ON t USING (NULL = NULL OR owner = 'x');
        CREATE POLICY gate ON t AS RESTRICTIVE USING (true);
        CREATE POLICY meta ON t USING (owner = user_metadata);
        CREATE POLICY weird ON t USING (owner = (SELECT 1));
        CREATE POLICY raw ON t USING (owner = t.raw_user_meta_data);
        CREATE POLICY other ON t USING (owner = t.owner);
        CREATE VIEW v AS SELECT id FROM t;";
    let (schema, _) = load_schema_with_skipped(sql, "postgres");
    let found: Vec<(&str, String)> = schema
        .policy_risks()
        .into_iter()
        .map(|found| {
            (
                found.rule.name(),
                sql[found.span]
                    .split_whitespace()
                    .nth(2)
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("permissive-policy", "open".to_string()),
            ("permissive-policy", "one".to_string()),
            ("user-editable-policy", "meta".to_string()),
            ("user-editable-policy", "raw".to_string()),
        ]
    );
}
