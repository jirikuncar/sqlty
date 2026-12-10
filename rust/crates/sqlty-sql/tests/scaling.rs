//! Editor and check work grows at worst linearly with the parts of a query: 16 times the
//! CTEs, `WHEN`s or nesting may cost at most 32 times, far from the 256 of a quadratic pass.

use std::hint::black_box;
use std::time::Duration;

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

#[cfg(unix)]
fn thread_time() -> Duration {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` is a valid `timespec` for the call to write.
    assert_eq!(
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut now) },
        0
    );
    Duration::new(now.tv_sec.unsigned_abs(), now.tv_nsec.unsigned_abs() as u32)
}

#[cfg(not(unix))]
fn thread_time() -> Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

fn best<T>(run: impl Fn() -> T) -> Duration {
    (0..3)
        .map(|_| {
            let start = thread_time();
            black_box(run());
            thread_time() - start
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

fn grows_linearly(query: impl Fn(usize) -> String) {
    grows_linearly_from(128, query);
}

fn grows_linearly_from(parts: usize, query: impl Fn(usize) -> String) {
    let (schema, _) = load_schema_with_skipped(&schema(), "postgres");
    let small = work(&query(parts), &schema);
    let large = work(&query(parts * 16), &schema);
    for ((name, small), (_, large)) in small.into_iter().zip(large) {
        assert!(
            large < small * 32 + Duration::from_millis(20),
            "{name}: {small:?} for {parts} parts, {large:?} for {}",
            parts * 16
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

#[test]
fn narrowing_a_large_enum_grows_linearly() {
    let narrowed = |n: usize| {
        let labels: Vec<String> = (0..n).map(|i| format!("'l{i}'")).collect();
        let labels = labels.join(", ");
        let (schema, _) = load_schema_with_skipped(
            &format!(
                "CREATE TYPE e AS ENUM ({labels}); CREATE TABLE t (m e NOT NULL, k e NOT NULL);"
            ),
            "postgres",
        );
        let sql =
            format!("SELECT m FROM t WHERE m IN ({labels}) AND m <> 'l0' AND (m = 'l1' OR m = k)");
        best(|| analyze_with_diagnostics(&sql, "postgres", Some(&schema)))
    };
    let (small, large) = (narrowed(1024), narrowed(16384));
    assert!(
        large < small * 32 + Duration::from_millis(20),
        "{small:?} for 1024 labels, {large:?} for 16384"
    );
}

#[test]
fn work_grows_linearly_with_operator_chains() {
    grows_linearly_from(32, |n| {
        let sum = vec!["u.id"; n].join(" + ");
        let text = vec!["u.name"; n].join(" || ");
        format!("SELECT {sum}, {text}, u.id FROM users u")
    });
}

#[test]
fn checking_grows_linearly_with_or_chains_in_where() {
    let (schema, _) = load_schema_with_skipped(
        "CREATE TABLE users (id INT PRIMARY KEY, age INT);
         CREATE TABLE orders (id INT PRIMARY KEY, user_id INT REFERENCES users (id));",
        "postgres",
    );
    let checked = |n: usize| {
        let ages: Vec<String> = (0..n).map(|i| format!("u.age = {i}")).collect();
        let exists: Vec<String> = (0..n)
            .map(|i| {
                format!("EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.id AND o.id = {i})")
            })
            .collect();
        let sql = format!(
            "SELECT u.id FROM users u WHERE ({}) AND ({})",
            ages.join(" OR "),
            exists.join(" OR ")
        );
        best(|| analyze_with_diagnostics(&sql, "postgres", Some(&schema)))
    };
    let (small, large) = (checked(48), checked(768));
    assert!(
        large < small * 32 + Duration::from_millis(20),
        "{small:?} for 48 terms, {large:?} for 768"
    );
}

#[test]
fn loading_grows_linearly_with_unnamed_checks() {
    let loaded = |n: usize| {
        let checks: Vec<String> = (0..n)
            .map(|i| format!("CHECK (kind <> 'k{i}' OR note IS NOT NULL)"))
            .collect();
        let ddl = format!(
            "CREATE TABLE t (kind TEXT NOT NULL, note TEXT, {}); ALTER TABLE t DROP CONSTRAINT t_check1;",
            checks.join(", ")
        );
        best(|| load_schema_with_skipped(&ddl, "postgres"))
    };
    let (small, large) = (loaded(128), loaded(2048));
    assert!(
        large < small * 32 + Duration::from_millis(20),
        "{small:?} for 128 checks, {large:?} for 2048"
    );
}

#[test]
fn loading_grows_linearly_with_nested_composites() {
    let loaded = |n: usize| {
        let types: Vec<String> = (1..n)
            .map(|i| format!("CREATE TYPE t{i} AS (x t{});", i - 1))
            .collect();
        let ddl = format!("CREATE TYPE t0 AS (x INT); {}", types.join(" "));
        best(|| load_schema_with_skipped(&ddl, "postgres"))
    };
    let (small, large) = (loaded(128), loaded(2048));
    assert!(
        large < small * 32 + Duration::from_millis(20),
        "{small:?} for 128 nested composites, {large:?} for 2048"
    );
}

#[test]
fn work_grows_linearly_with_boolean_chains() {
    grows_linearly_from(16, |n| {
        let terms: Vec<String> = (0..n).map(|i| format!("w.c{i} = {i}")).collect();
        format!(
            "SELECT {}, {}, u.id FROM users u, wide w",
            terms.join(" OR "),
            terms.join(" AND ")
        )
    });
}

#[test]
fn checking_grows_linearly_with_check_arms() {
    let checked = |n: usize| {
        let columns: Vec<String> = (0..n).map(|i| format!("c{i} TEXT")).collect();
        let arms: Vec<String> = (0..n)
            .map(|i| format!("(kind = 'k{i}' AND c{i} IS NOT NULL)"))
            .collect();
        let (schema, _) = load_schema_with_skipped(
            &format!(
                "CREATE TABLE wide (id INT PRIMARY KEY, kind TEXT NOT NULL, {}, CHECK ({}))",
                columns.join(", "),
                arms.join(" OR ")
            ),
            "postgres",
        );
        let sql = "SELECT kind, c0, c1 FROM wide WHERE kind = 'k0'";
        best(|| analyze_with_diagnostics(sql, "postgres", Some(&schema)))
    };
    let (small, large) = (checked(16), checked(256));
    assert!(
        large < small * 32 + Duration::from_millis(20),
        "{small:?} for 16 arms, {large:?} for 256"
    );
}
