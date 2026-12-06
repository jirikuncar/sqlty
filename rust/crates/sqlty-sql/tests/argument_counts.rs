//! `argument-count-mismatch`: calls of built-in functions that none of their overloads take.

use sqlty_sql::analyzer::{load_schema_with_skipped, parse};
use sqlty_sql::diagnostics::Rule;

const SCHEMA: &str = "CREATE TABLE users (id INTEGER, name TEXT);
    CREATE FUNCTION lpad(n INTEGER) RETURNS TEXT LANGUAGE sql AS $$ SELECT n::text $$;";

fn reported(sql: &str, dialect: &str) -> Vec<(String, Option<String>)> {
    let schema = load_schema_with_skipped(SCHEMA, dialect).0;
    parse(sql, dialect)
        .analyze_with_diagnostics(Some(&schema))
        .1
        .into_iter()
        .filter(|found| found.rule == Rule::ArgumentCountMismatch)
        .map(|found| (found.message, found.span.map(|span| sql[span].to_string())))
        .collect()
}

fn message(sql: &str, dialect: &str) -> String {
    reported(sql, dialect)
        .into_iter()
        .map(|(message, _)| message)
        .collect()
}

#[test]
fn a_call_no_overload_takes_is_reported_at_its_name() {
    assert_eq!(
        reported("SELECT id FROM users WHERE lower(name, 1) = ''", "postgres"),
        [(
            "`lower` takes 1 argument, got 2: lower(text) -> text; lower(anyrange) -> \
             anyelement; lower(anymultirange) -> anyelement"
                .to_string(),
            Some("lower".to_string())
        )]
    );
    assert_eq!(
        message("SELECT concat() FROM users", "postgres"),
        "`concat` takes at least 1 argument, got 0: concat(val1: \"any\"[, val2: \"any\", ...]) -> text"
    );
    assert!(
        message("SELECT ltrim(name, 'a', 'b') FROM users", "postgres")
            .starts_with("`ltrim` takes 1 or 2 arguments, got 3")
    );
    assert!(message("SELECT json_serialize_sql()", "duckdb")
        .starts_with("`json_serialize_sql` takes 1 to 5 arguments, got 0"));
    assert!(message("SELECT make_timestamp(1, 2, 3)", "duckdb")
        .starts_with("`make_timestamp` takes 1 or 6 arguments, got 3"));
    assert!(message("SELECT random(1)", "postgres").starts_with("`random` takes 0 or 2 arguments"));
    assert_eq!(
        message("SELECT LEFT(name) FROM users", "mysql"),
        "`left` takes 2 arguments, got 1: left(str, len)"
    );
}

#[test]
fn substring_of_one_argument_is_counted_as_a_call() {
    assert_eq!(
        reported("SELECT SUBSTRING(name) FROM users", "postgres")
            .into_iter()
            .map(|(_, span)| span)
            .collect::<Vec<_>>(),
        [Some("SUBSTRING".to_string())]
    );
    assert_eq!(
        reported(
            "SELECT substring(name, 1), substr(\n  upper(name)) FROM users",
            "postgres"
        )
        .into_iter()
        .map(|(_, span)| span)
        .collect::<Vec<_>>(),
        [Some("substr".to_string())]
    );
    assert!(message("SELECT substr(name) FROM users", "postgres")
        .starts_with("`substr` takes 2 or 3 arguments, got 1"));
    assert!(message("SELECT substring(name) FROM users", "mysql")
        .starts_with("`substring` takes 2 or 3 arguments, got 1"));
    assert!(reported(
        "SELECT substr(name, 2), substring(name FROM 2), substring(name FOR 1) FROM users",
        "postgres"
    )
    .is_empty());
}

#[test]
fn a_star_is_an_argument_of_count_only() {
    assert!(message("SELECT upper(*) FROM users", "postgres")
        .starts_with("`upper` takes no `*`, only `count` does: upper(text) -> text"));
    assert!(reported("SELECT count(*) FROM users", "postgres").is_empty());
    assert!(reported("SELECT row_to_json(u.*) FROM users u", "postgres").is_empty());
    assert!(reported("SELECT lower(*) FROM users", "duckdb").is_empty());
}

#[test]
fn calls_whose_arguments_are_not_counted_are_not_reported() {
    for sql in [
        "SELECT ltrim(name), ltrim(name, 'x'), coalesce(id, id, id) FROM users",
        "SELECT lpad(id) FROM users",
        "SELECT make_interval(days => 1)",
        "SELECT rank(1) WITHIN GROUP (ORDER BY id) FROM users",
        "SELECT no_such_function(1, 2) FROM users",
        "SELECT current_date",
    ] {
        assert!(reported(sql, "postgres").is_empty(), "{sql}");
    }
    assert!(reported("SELECT lower(name, 1) FROM users", "clickhouse").is_empty());
    assert!(reported(
        "SELECT substr(name), substring(name) FROM users",
        "clickhouse"
    )
    .is_empty());
}

#[test]
fn a_substr_the_schema_defines_is_not_counted() {
    let schema = load_schema_with_skipped(
        "CREATE TABLE users (name TEXT);
        CREATE FUNCTION substr(t TEXT) RETURNS TEXT LANGUAGE sql AS $$ SELECT t $$;",
        "postgres",
    )
    .0;
    let found = parse("SELECT substr(name) FROM users", "postgres")
        .analyze_with_diagnostics(Some(&schema))
        .1;
    assert!(!found.iter().any(|d| d.rule == Rule::ArgumentCountMismatch));
}

#[test]
fn a_mismatched_call_in_the_select_list_explains_its_untyped_column() {
    let schema = load_schema_with_skipped(SCHEMA, "postgres").0;
    for sql in [
        "SELECT coalesce() FROM users",
        "WITH c AS (SELECT upper() AS x) SELECT x FROM c",
    ] {
        let rules: Vec<Rule> = parse(sql, "postgres")
            .analyze_with_diagnostics(Some(&schema))
            .1
            .into_iter()
            .map(|found| found.rule)
            .collect();
        assert_eq!(rules, [Rule::ArgumentCountMismatch], "{sql}");
    }
}

#[test]
fn postgres_reports_argument_types_no_overload_takes() {
    let schema = load_schema_with_skipped(
        "CREATE TABLE t (n TEXT, d DATE, t TIME, m MONEY, u UUID, i INT, a INT[]);",
        "postgres",
    )
    .0;
    let rejected = |sql: &str, dialect: &str| -> Vec<String> {
        parse(sql, dialect)
            .analyze_with_diagnostics(Some(&schema))
            .1
            .into_iter()
            .filter(|found| found.rule == Rule::RejectedQuery)
            .map(|found| found.message)
            .collect()
    };
    for (sql, expected) in [
        (
            "SELECT sum(n) FROM t",
            Some("no PostgreSQL `sum` takes (TEXT)"),
        ),
        (
            "SELECT abs(t) FROM t",
            Some("no PostgreSQL `abs` takes (TIME)"),
        ),
        (
            "SELECT lower(m) FROM t",
            Some("no PostgreSQL `lower` takes (MONEY)"),
        ),
        (
            "SELECT upper(u) FROM t",
            Some("no PostgreSQL `upper` takes (UUID)"),
        ),
        ("SELECT to_char(t, 'x') FROM t", None),
        ("SELECT sum(m) FROM t", None),
        ("SELECT array_length(a, 1) FROM t", None),
        ("SELECT sum(i) FILTER (WHERE i > 1) FROM t", None),
        ("SELECT now()", None),
        ("SELECT lower(n, 1) FROM t", None),
    ] {
        assert_eq!(
            rejected(sql, "postgres"),
            expected.into_iter().map(String::from).collect::<Vec<_>>(),
            "{sql}"
        );
    }
    assert_eq!(
        rejected("SELECT sum(n) FROM t", "sqlite"),
        Vec::<String>::new()
    );
}
