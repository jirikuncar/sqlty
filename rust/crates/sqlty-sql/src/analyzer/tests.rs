use super::preprocess::{parse_query, PARSES};
use super::*;

#[test]
fn test_a_query_is_parsed_once() {
    for (sql, dialect) in [
        ("SELECT 1", SqlDialect::Postgres),
        (
            "SELECT %s, 'TABLE t' FROM t FOR NO KEY UPDATE",
            SqlDialect::Postgres,
        ),
        ("SELECT 7 MOD 3", SqlDialect::MySql),
        (
            "SELECT a FROM t WHERE a BETWEEN SYMMETRIC 1 AND 2",
            SqlDialect::Postgres,
        ),
    ] {
        PARSES.with(|n| n.set(0));
        assert!(parse_query(sql, dialect).is_some(), "{sql}");
        assert_eq!(PARSES.with(std::cell::Cell::get), 1, "{sql}");
    }
}

fn without_hints(sql: &str) -> Option<String> {
    parse_function_without_hints(sql).map(|stmts| stmts[0].to_string())
}

fn without_hints_expected(plain: &str) -> Option<String> {
    let stmts = parse_ddl(plain, SqlDialect::Postgres);
    Some(stmts.expect(plain)[0].to_string())
}

#[test]
fn planner_hints_are_dropped_where_sqlparser_stops() {
    for (sql, expected) in [
        (
            "CREATE FUNCTION f(rows int, cost int) RETURNS TABLE (cost numeric) LANGUAGE sql \
             STABLE ROWS 1 COST 0.5 NOT LEAKPROOF SUPPORT pg_catalog.f_support PARALLEL SAFE \
             AS $_$ SELECT 1 FROM t ORDER BY a ROWS 2 $_$",
            "CREATE FUNCTION f(rows int, cost int) RETURNS TABLE (cost numeric) LANGUAGE sql \
             STABLE PARALLEL SAFE AS $_$ SELECT 1 FROM t ORDER BY a ROWS 2 $_$",
        ),
        (
            "CREATE FUNCTION f() RETURNS SETOF public.support LANGUAGE sql ROWS 1e+06 \
             COST /* c */ .5 SUPPORT s . \"F\" NOT -- c\n LEAKPROOF AS 'it''s'",
            "CREATE FUNCTION f() RETURNS SETOF public.support LANGUAGE sql AS 'it''s'",
        ),
        (
            "CREATE FUNCTION f(leakproof bool) RETURNS leakproof LANGUAGE sql COST +1_000 \
             SET search_path = support, leakproof SET search_path TO rows RETURN leakproof",
            "CREATE FUNCTION f(leakproof bool) RETURNS leakproof LANGUAGE sql \
             SET search_path = support, leakproof SET search_path TO rows RETURN leakproof",
        ),
    ] {
        assert_eq!(
            without_hints(sql),
            without_hints_expected(expected),
            "{sql}"
        );
    }
    assert_eq!(
        without_hints("CREATE FUNCTION f() RETURNS int LANGUAGE sql WINDOW COST 5 AS 'SELECT 1'"),
        None
    );
}

#[test]
fn planner_hints_spare_names_that_collide_with_them() {
    let pairs: Vec<&str> = include_str!("planner_hints.sql")
        .split(";\n")
        .map(str::trim)
        .filter(|sql| !sql.is_empty())
        .collect();
    assert_eq!(pairs.len(), 234);
    for pair in pairs.chunks(2) {
        assert_eq!(
            without_hints(pair[0]),
            without_hints_expected(pair[1]),
            "{}",
            pair[0]
        );
    }
}
