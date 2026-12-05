use sqlty_sql::analyzer::*;
#[test]
fn parsed_returns_rows_as_the_free_function_did() {
    for sql in [
        "SELECT 1",
        "WITH c AS (SELECT 1) SELECT * FROM c",
        "INSERT INTO t VALUES (1)",
        "INSERT INTO t VALUES (1) RETURNING id",
        "UPDATE t SET a = 1",
        "DELETE FROM t RETURNING *",
        "CREATE TABLE t (a INT)",
        "BEGIN",
        "",
        "SELEC 1",
    ] {
        for dialect in ["postgres", "mysql", "sqlite"] {
            assert_eq!(
                parse(sql, dialect).returns_rows(),
                returns_rows(sql, dialect),
                "{sql}"
            );
        }
    }
    assert!(returns_rows("DELETE FROM t RETURNING *", "postgres"));
    assert!(returns_rows("SELEC 1", "postgres"));
    assert!(!returns_rows("INSERT INTO t VALUES (1)", "postgres"));
    assert!(!returns_rows("CREATE TABLE t (a INT)", "postgres"));
    assert!(!returns_rows("BEGIN", "postgres"));
    assert!(!returns_rows("", "postgres"));
}

#[test]
fn writes_and_schema_changes_return_no_rows() {
    for sql in [
        "INSERT INTO t VALUES (1)",
        "UPDATE t SET a = 1",
        "DELETE FROM t",
        "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE",
        "CREATE TABLE t (a INT)",
        "CREATE INDEX i ON t (a)",
        "CREATE VIEW v AS SELECT 1",
        "ALTER TABLE t ADD COLUMN b INT",
        "DROP TABLE t",
        "TRUNCATE t",
        "WITH s AS (SELECT 1 AS a) INSERT INTO t SELECT a FROM s",
    ] {
        assert!(parse(sql, "postgres").returns_no_rows(), "{sql}");
    }
    for sql in [
        "SELECT 1",
        "WITH d AS (DELETE FROM t RETURNING id) SELECT * FROM d",
        "INSERT INTO t VALUES (1) RETURNING id",
        "WITH s AS (SELECT 1 AS a) INSERT INTO t SELECT a FROM s RETURNING a",
        "SHOW search_path",
        "EXPLAIN DELETE FROM t",
        "BEGIN",
        "SELEC 1",
        "",
    ] {
        assert!(!parse(sql, "postgres").returns_no_rows(), "{sql}");
    }
}

#[test]
fn parsed_columns_equal_analyze_select() {
    for sql in ["SELECT 1 AS a, 'x'", "DELETE FROM t", "SELEC 1", ""] {
        assert_eq!(
            parse(sql, "postgres").columns(None),
            analyze_select(sql, "postgres", None),
            "{sql}"
        );
    }
}
