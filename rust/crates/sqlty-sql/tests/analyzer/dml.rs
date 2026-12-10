use crate::support::*;
use sqlty_sql::analyzer::*;
#[test]
fn returning_columns_in_queries() {
    let ddl = "CREATE TABLE t (id SERIAL PRIMARY KEY, name TEXT NOT NULL, note TEXT); \
               CREATE TABLE u (id INT, extra INT)";
    let queries = [
        "INSERT INTO t (name) VALUES ('a') RETURNING id, name, note",
        "INSERT INTO t (name) VALUES ('a') RETURNING *",
        "INSERT INTO t (name) VALUES ('a') RETURNING id AS new_id, upper(name) AS shout",
        "UPDATE t SET note = 'x' RETURNING *",
        "UPDATE t SET note = u.extra::text FROM u WHERE t.id = u.id RETURNING *",
        "UPDATE t SET note = u.extra::text FROM u WHERE t.id = u.id RETURNING t.id, extra",
        "DELETE FROM t USING u WHERE t.id = u.id RETURNING t.*",
        "DELETE FROM t WHERE id = 1 RETURNING nope",
        "INSERT INTO t (name) VALUES ('a')",
        "INSERT INTO missing (a) VALUES (1) RETURNING a",
    ];
    insta::assert_snapshot!(reports(&queries, "postgres", Some(ddl)));
}

#[test]
#[rustfmt::skip]
fn which_statements_return_rows() {
    let merge = "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE";
    let cases: &[(&str, &str, bool, bool)] = &[
        ("postgres", "SELECT 1", true, false),
        ("postgres", "VALUES (1)", true, false),
        ("postgres", "WITH c AS (SELECT 1) SELECT * FROM c", true, false),
        ("postgres", "WITH d AS (DELETE FROM t RETURNING id) SELECT * FROM d", true, false),
        ("postgres", "INSERT INTO t (a) VALUES (1)", false, true),
        ("postgres", "INSERT INTO t (a) VALUES (1) RETURNING a", true, false),
        ("postgres", "UPDATE t SET a = 1", false, true),
        ("postgres", "UPDATE t SET a = 1 RETURNING *", true, false),
        ("postgres", "DELETE FROM t", false, true),
        ("postgres", "DELETE FROM t RETURNING a", true, false),
        ("postgres", "WITH d AS (SELECT 1) DELETE FROM t WHERE a IN (SELECT * FROM d)", false, true),
        ("postgres", "WITH d AS (SELECT 1) DELETE FROM t WHERE a IN (SELECT * FROM d) RETURNING a", true, false),
        ("postgres", "WITH s AS (SELECT 1 AS a) INSERT INTO t SELECT a FROM s", false, true),
        ("postgres", "WITH s AS (SELECT 1 AS a) INSERT INTO t SELECT a FROM s RETURNING a", true, false),
        ("postgres", merge, false, true),
        ("postgres", "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE RETURNING t.id", true, false),
        ("postgres", "CREATE TABLE t (a INT)", false, true),
        ("postgres", "CREATE INDEX i ON t (a)", false, true),
        ("postgres", "CREATE VIEW v AS SELECT 1", false, true),
        ("postgres", "ALTER TABLE t ADD COLUMN b INT", false, true),
        ("postgres", "DROP TABLE t", false, true),
        ("postgres", "TRUNCATE t", false, true),
        ("postgres", "BEGIN", false, false),
        ("postgres", "COMMIT", false, false),
        ("postgres", "SET CONSTRAINTS a, \"b\".c DEFERRED", false, false),
        ("postgres", "DO $$ BEGIN END $$", false, false),
        ("postgres", "DO LANGUAGE plpgsql 'BEGIN END'", false, false),
        ("postgres", "DO 'BEGIN END' LANGUAGE plpgsql", false, false),
        ("postgres", "SHOW search_path", false, false),
        ("postgres", "EXPLAIN DELETE FROM t", false, false),
        ("postgres", "", false, false),
        ("postgres", "SELEC 1", true, false),
        ("postgres", "SELEC nope", true, false),
        ("mysql", "SELECT 1", true, false),
        ("mysql", "INSERT INTO t (a) VALUES (1)", false, true),
        ("mysql", "UPDATE t SET a = 1", false, true),
        ("mysql", "DELETE FROM t", false, true),
        ("mysql", "CREATE TABLE t (a INT)", false, true),
        ("mysql", "BEGIN", false, false),
        ("mysql", "SELEC 1", true, false),
        ("sqlite", "SELECT 1", true, false),
        ("sqlite", "INSERT INTO t (a) VALUES (1)", false, true),
        ("sqlite", "INSERT INTO t (a) VALUES (1) RETURNING a", true, false),
        ("sqlite", "DELETE FROM t", false, true),
        ("sqlite", "DELETE FROM t RETURNING *", true, false),
        ("sqlite", "CREATE TABLE t (a INT)", false, true),
        ("sqlite", "BEGIN", false, false),
        ("sqlite", "SELEC 1", true, false),
    ];
    for (dialect, sql, rows, no_rows) in cases {
        assert_eq!(returns_rows(sql, dialect), *rows, "{dialect}: {sql}");
        let parsed = parse(sql, dialect);
        assert_eq!(parsed.returns_rows(), *rows, "parsed {dialect}: {sql}");
        assert_eq!(parsed.returns_no_rows(), *no_rows, "{dialect}: {sql}");
    }
}

#[test]
fn returning_lists_the_items_of_the_statement() {
    let items = |sql: &str| analyze_select(sql, "postgres", None).map(|columns| columns.len());
    assert_eq!(
        items("INSERT INTO t (a) VALUES (1) RETURNING a, b"),
        Some(2)
    );
    assert_eq!(items("UPDATE t SET a = 1 RETURNING *"), Some(1));
    assert_eq!(items("DELETE FROM t RETURNING a"), Some(1));
    assert_eq!(items("DELETE FROM t"), None);
}

#[test]
fn assigned_columns_spread_tuples() {
    let schema = load_schema("CREATE TABLE t (a INT, b TEXT, c DATE)", "postgres");
    let found = analyze_params(
        "UPDATE t SET (a, b) = ($1, $2), c = $3",
        "postgres",
        Some(&schema),
    )
    .unwrap();
    let types: Vec<_> = found.iter().map(|p| p.python_type.as_deref()).collect();
    assert_eq!(types, [Some("int"), Some("str"), Some("datetime.date")]);
}

#[test]
fn the_scope_of_dml_is_its_target_plus_extra_sources() {
    let schema = load_schema(
        "CREATE TABLE public.users (a INT); CREATE TABLE t (a INT); CREATE TABLE u (a INT, id INT)",
        "postgres",
    );
    let rule_names = |sql: &str| -> Vec<&'static str> {
        analyze_with_diagnostics(sql, "postgres", Some(&schema))
            .1
            .iter()
            .map(|d| d.rule.name())
            .collect()
    };
    let type_of = |sql: &str| infer_type(sql, "postgres", Some(&schema));
    assert_eq!(
        type_of("INSERT INTO Public.Users (a) VALUES (1) RETURNING users.a").as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(
        rule_names("INSERT INTO Public.Users (a) VALUES (1) RETURNING nope"),
        ["unknown-column"]
    );
    assert_eq!(
        rule_names("UPDATE t SET a = 1 WHERE a = 2 RETURNING nope"),
        ["unknown-column"]
    );
    assert_eq!(
        rule_names("DELETE FROM t AS x WHERE x.a = 1 RETURNING x.a"),
        [] as [&str; 0]
    );
    assert_eq!(
        rule_names("DELETE FROM t AS x WHERE x.a = 1 RETURNING nope"),
        ["unknown-column"]
    );
    for sql in [
        "UPDATE t SET a = u.a FROM u WHERE t.a = u.a RETURNING u.id",
        "DELETE FROM t USING u WHERE t.a = u.a RETURNING u.id",
        "MERGE INTO t USING u ON t.a = u.a WHEN MATCHED THEN DELETE RETURNING u.id",
    ] {
        assert_eq!(rule_names(sql), [] as [&str; 0], "{sql}");
    }
}
