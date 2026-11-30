//! Editor and check work grows at worst linearly with the parts of a query: 16 times the
//! CTEs, `WHEN`s or nesting may cost at most 32 times, far from the 256 of a quadratic pass.

use std::hint::black_box;
use std::time::{Duration, Instant};

use sqlty_sql::analyzer::{
    analyze_with_diagnostics, complete, definition, hover, load_schema_with_skipped,
    signature_help, SchemaData,
};
use sqlty_sql::highlight::highlight;

fn schema() -> String {
    let columns: Vec<String> = (0..2048).map(|i| format!("c{i} INT")).collect();
    format!(
        "CREATE TABLE users (id INT PRIMARY KEY, name TEXT); CREATE TABLE wide ({});",
        columns.join(", ")
    )
}

fn best<T>(run: impl Fn() -> T) -> Duration {
    (0..3)
        .map(|_| {
            let start = Instant::now();
            black_box(run());
            start.elapsed()
        })
        .min()
        .unwrap_or_default()
}

fn work(sql: &str, schema: &SchemaData) -> [(&'static str, Duration); 6] {
    let at = sql.rfind("u.id").map_or(0, |at| at + 2);
    let dialect = "postgres";
    [
        (
            "check",
            best(|| analyze_with_diagnostics(sql, dialect, Some(schema))),
        ),
        (
            "complete",
            best(|| complete(sql, at, dialect, Some(schema), 50)),
        ),
        ("hover", best(|| hover(sql, at, dialect, Some(schema)))),
        (
            "definition",
            best(|| definition(sql, at, dialect, Some(schema), None)),
        ),
        (
            "signature",
            best(|| signature_help(sql, at, dialect, Some(schema))),
        ),
        ("highlight", best(|| highlight(sql, dialect, Some(schema)))),
    ]
}

/// `query` of 2048 parts costs at most twice the 16 times of a linear pass over 128.
fn grows_linearly(query: impl Fn(usize) -> String) {
    let (schema, _) = load_schema_with_skipped(&schema(), "postgres");
    let small = work(&query(128), &schema);
    let large = work(&query(2048), &schema);
    for ((name, small), (_, large)) in small.into_iter().zip(large) {
        assert!(
            large < small * 32 + Duration::from_millis(20),
            "{name}: {small:?} for 128 parts, {large:?} for 2048"
        );
    }
}

#[test]
fn work_grows_linearly_with_ctes() {
    grows_linearly(|n| {
        let ctes: Vec<String> = (0..n)
            .map(|i| format!("c{i} AS (SELECT id, name FROM users)"))
            .collect();
        format!("WITH {} SELECT u.id FROM c0 u", ctes.join(", "))
    });
}

#[test]
fn work_grows_linearly_with_whens() {
    grows_linearly(|n| {
        let whens: Vec<String> = (0..n)
            .map(|i| format!("WHEN u.id = {i} THEN lower(u.name)"))
            .collect();
        format!("SELECT CASE {} END, u.id FROM users u", whens.join(" "))
    });
}

#[test]
fn work_grows_linearly_with_whens_on_distinct_columns() {
    grows_linearly(|n| {
        let whens: Vec<String> = (0..n)
            .map(|i| format!("WHEN w.c{i} IS NULL THEN 0"))
            .collect();
        format!(
            "SELECT CASE {} ELSE 1 END, u.id FROM users u, wide w",
            whens.join(" ")
        )
    });
}

#[test]
fn work_grows_linearly_with_nested_subqueries() {
    grows_linearly(|n| {
        let open = "(SELECT id, name FROM ".repeat(n);
        let close: String = (0..n).map(|i| format!(") AS s{i}")).collect();
        format!("SELECT u.id FROM {open}users{close} u")
    });
}

#[test]
fn work_grows_linearly_with_statements() {
    grows_linearly(|n| "SELECT a.id FROM users a; ".repeat(n) + "SELECT u.id FROM users u");
}
