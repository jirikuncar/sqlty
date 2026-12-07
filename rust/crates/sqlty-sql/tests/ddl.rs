//! How a schema's text is split into statements, through `analyzer::statement_ranges`.

use sqlty_sql::analyzer;

fn sqls<'a>(sql: &'a str, dialect: &str) -> Vec<&'a str> {
    analyzer::statement_ranges(sql, dialect)
        .into_iter()
        .map(|range| &sql[range])
        .collect()
}

#[test]
fn split_respects_quotes_and_bodies() {
    assert_eq!(
        sqls(
            "SELECT ';' ; -- a;b\nCREATE FUNCTION f() AS $$ x; y; $$; /* ; */ SELECT $t$;$t$",
            "postgres"
        ),
        [
            "SELECT ';'",
            "CREATE FUNCTION f() AS $$ x; y; $$",
            "SELECT $t$;$t$"
        ]
    );
    assert_eq!(
        sqls("SELECT $1; SELECT 'it''s;'", "postgres"),
        ["SELECT $1", "SELECT 'it''s;'"]
    );
    assert_eq!(
        sqls("SELECT E'a\\';b'; SELECT 1", "postgres"),
        ["SELECT E'a\\';b'", "SELECT 1"]
    );
}

#[test]
fn quotes_comments_and_dollars_do_not_split_a_statement() {
    assert_eq!(sqls("SELECT 'x", "postgres"), ["SELECT 'x"]);
    assert_eq!(
        sqls("CREATE TABLE a$b (c INT); SELECT $1$", "postgres"),
        ["CREATE TABLE a$b (c INT)", "SELECT $1$"]
    );
    assert_eq!(
        sqls("/* a /* b; */ c; */ SELECT 1", "postgres"),
        ["SELECT 1"]
    );
    assert_eq!(sqls("# c;\nSELECT 1", "mysql"), ["SELECT 1"]);
}

#[test]
fn planner_hints_load_like_the_function_without_them() {
    let function_as_loaded = |ddl: &str| {
        let (schema, skipped) = analyzer::load_schema_with_skipped(ddl, "postgres");
        let name = sqlty_sql::regex(r"(?is)^(?:--[^\n]*\n)*.*?function\s+(.+?)\s*\(")
            .captures(ddl)
            .unwrap()[1]
            .to_string();
        let rows = format!("SELECT * FROM {name}()");
        let at = name
            .rfind(|c: char| c.is_alphanumeric() || c == '_')
            .unwrap();
        let hover = analyzer::hover(&rows, 14 + at, "postgres", Some(&schema)).map(|h| h.contents);
        let columns = analyzer::analyze_select(&rows, "postgres", Some(&schema));
        let (scalar, found) = analyzer::analyze_with_diagnostics(
            &format!("SELECT {name}()"),
            "postgres",
            Some(&schema),
        );
        let found: Vec<String> = found.into_iter().map(|d| d.message).collect();
        format!("{skipped:?}\n{hover:?}\n{columns:?}\n{scalar:?}\n{found:?}")
    };
    let cases = [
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
    ];
    let pairs: Vec<&str> = include_str!("planner_hints.sql")
        .split(";\n")
        .map(str::trim)
        .filter(|sql| !sql.is_empty())
        .collect();
    assert_eq!(pairs.len(), 234);
    let pairs = pairs.chunks(2).map(|pair| (pair[0], pair[1]));
    for (hinted, plain) in cases.into_iter().chain(pairs) {
        let loaded = function_as_loaded(plain);
        assert!(loaded.starts_with("[]\n"), "{plain}: {loaded}");
        assert_eq!(function_as_loaded(hinted), loaded, "{hinted}");
    }
    let window = "CREATE FUNCTION f() RETURNS int LANGUAGE sql WINDOW COST 5 AS 'SELECT 1'";
    let (_, skipped) = analyzer::load_schema_with_skipped(window, "postgres");
    assert_eq!(skipped.len(), 1);
}
