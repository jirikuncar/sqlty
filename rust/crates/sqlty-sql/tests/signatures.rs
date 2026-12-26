//! The function catalog through `sqlty_sql::signatures`.

use sqlty_sql::signatures::{signatures, with_prefix};
use sqlty_sql::Dialect;

#[test]
fn arity() {
    let now = &signatures(Dialect::POSTGRES, "now")[0];
    assert!(now.accepts(0) && !now.accepts(1));
    assert_eq!(now.parameter(0), None);
    assert_eq!(now.parameter_label(0), None);

    let left = &signatures(Dialect::POSTGRES, "left")[0];
    assert_eq!(left.parameter(1), Some(1));
    assert_eq!(left.parameter(2), None);
    assert_eq!(left.parameter_label(1), Some("n: integer"));

    let coalesce = &signatures(Dialect::POSTGRES, "Coalesce")[0];
    assert!(coalesce.accepts(1) && coalesce.accepts(9) && !coalesce.accepts(0));
    assert_eq!(coalesce.parameter(5), Some(0));
    assert_eq!(coalesce.returns, "anyelement");
}

#[test]
fn dialects() {
    let generic = signatures(Dialect::Other("generic"), "left");
    assert_eq!(generic, signatures(Dialect::POSTGRES, "left"));
    assert!(signatures(Dialect::ClickHouse, "left").is_empty());
    let duckdb = &signatures(Dialect::Other("duckdb"), "left")[0];
    assert_eq!(
        duckdb.label,
        "left(string: VARCHAR, count: BIGINT) -> VARCHAR"
    );
    assert_eq!(
        duckdb.url(),
        "https://duckdb.org/docs/2.0/sql/functions/text.html"
    );
    let mysql = &signatures(Dialect::MYSQL, "LEFT")[0];
    assert_eq!((mysql.label, mysql.returns), ("left(str, len)", ""));
    assert_eq!(
        mysql.url(),
        "https://dev.mysql.com/doc/refman/8.4/en/string-functions.html"
    );
    assert!(signatures(Dialect::POSTGRES, "no_such_function").is_empty());
}

#[test]
fn functions_by_prefix() {
    let names = |prefix| -> Vec<_> {
        with_prefix(Dialect::POSTGRES, prefix)
            .map(|overloads| (overloads[0].name, overloads.len()))
            .collect()
    };
    assert_eq!(names("COAL"), [("coalesce", 1)]);
    assert_eq!(names("ltri"), [("ltrim", 2)]);
    assert!(names("zzz").is_empty());
    assert!(names("é").is_empty());
    let all = names("");
    assert!(
        all.windows(2).all(|w| w[0].0 < w[1].0),
        "one entry per name, in order"
    );
    assert_eq!(with_prefix(Dialect::ClickHouse, "").count(), 0);
}

#[test]
fn every_overload_documents_its_page() {
    let url = signatures(Dialect::POSTGRES, "date_trunc")
        .first()
        .expect("date_trunc")
        .url();
    assert_eq!(
        url,
        "https://www.postgresql.org/docs/19/functions-datetime.html#FUNCTIONS-DATETIME-TABLE"
    );
}

#[test]
fn signature_help_at_the_edges() {
    use sqlty_sql::analyzer::signature_help;

    let help = signature_help("(SELECT upper(", 14, "postgres", None).expect("upper");
    assert_eq!(help.name, 8..13);
    assert_eq!(
        signature_help("SELECT upper('é", 15, "postgres", None),
        None
    );
    let help = signature_help("upper(lower(", 6, "postgres", None).expect("upper");
    assert_eq!(help.name, 0..5);
}

#[expect(clippy::expect_used, reason = "a case without a cursor fails the test")]
fn active(sql: &str) -> Option<String> {
    use sqlty_sql::analyzer::signature_help;

    let cursor = sql.find('|').expect("a cursor");
    let help = signature_help(&sql.replacen('|', "", 1), cursor, "postgres", None)?;
    let signature = &help.signatures[help.active_signature];
    Some(match help.active_parameter {
        Some(p) => {
            let (start, end) = signature.parameters[p].label;
            let label = signature.label;
            format!(
                "{}**{}**{}",
                &label[..start],
                &label[start..end],
                &label[end..]
            )
        }
        None => signature.label.to_string(),
    })
}

#[test]
#[rustfmt::skip]
fn signature_help_cases() {
    for (sql, expected) in [
        ("SELECT left(name, |", Some("left(string: text, **n: integer**) -> text")),
        ("SELECT left(name, 3, |", Some("left(string: text, n: integer) -> text")),
        ("SELECT date_trunc(|", Some("date_trunc(**text**, timestamp) -> timestamp")),
        ("SELECT coalesce(a, b, |", Some("coalesce(**value: anyelement**, ...) -> anyelement")),
        ("SELECT upper(left(name, |", Some("left(string: text, **n: integer**) -> text")),
        ("SELECT \"upper\"(|", Some("upper(**text**) -> text")),
        ("SELECT make_interval(days => |", Some("make_interval([years: int[, months: int[, weeks: int[, **days: int**[, hours: int[, mins: int[, secs: double precision]]]]]]]) -> interval")),
        ("SELECT make_interval(days => 1, |", Some("make_interval([years: int[, months: int[, weeks: int[, days: int[, hours: int[, mins: int[, secs: double precision]]]]]]]) -> interval")),
        ("SELECT make_interval(days := |", Some("make_interval([years: int[, months: int[, weeks: int[, **days: int**[, hours: int[, mins: int[, secs: double precision]]]]]]]) -> interval")),
        ("SELECT left(ARRAY['a', 'b'], |", Some("left(string: text, **n: integer**) -> text")),
        ("SELECT upper(ARRAY[|", None),
        ("SELECT make_interval(nope => |", Some("make_interval([years: int[, months: int[, weeks: int[, days: int[, hours: int[, mins: int[, secs: double precision]]]]]]]) -> interval")),
        ("SELECT \"UPPER\"(|", None),
        ("SELECT (a + |", None),
        ("SELECT upper((|", None),
        ("SELECT a FROM t WHERE a IN (|", None),
        ("SELECT upper('a, |", None),
        ("SELECT name|", None),
        ("SELECT no_such_function(|", None),
        ("INSERT INTO point (|", None),
        ("INSERT INTO public.point (|", None),
        ("INSERT INTO point VALUES (1, |", None),
        ("CREATE TABLE IF NOT EXISTS point (|", None),
        ("SELECT 1 + upper(|", Some("upper(**text**) -> text")),
        ("SELECT left(lower(name), |", Some("left(string: text, **n: integer**) -> text")),
        ("SELECT a, upper(|", Some("upper(**text**) -> text")),
    ] {
        assert_eq!(active(sql).as_deref(), expected, "{sql}");
    }
}

#[test]
fn signature_help_links_the_oldest_allowed_version() {
    use sqlty_sql::analyzer::{
        load_schema_with_skipped, signature_help, Databases, SchemaData, DEFAULT,
    };

    let (schema, _) = load_schema_with_skipped("", "postgres");
    let databases = Databases {
        name: DEFAULT.to_string(),
        absent: true,
        others: Vec::new(),
        versions: vec![(DEFAULT.to_string(), ">=16".parse().unwrap())],
    };
    let schema = SchemaData::with_databases(&schema, databases);
    let sql = "SELECT upper('a')";
    let help = signature_help(sql, sql.find('\'').unwrap(), "postgres", Some(&schema)).unwrap();
    assert_eq!(
        help.url(&help.signatures[help.active_signature]),
        "https://www.postgresql.org/docs/16/functions-string.html#FUNCTIONS-STRING-SQL"
    );
    let unversioned = signature_help(sql, sql.find('\'').unwrap(), "postgres", None).unwrap();
    assert_eq!(
        unversioned.url(&unversioned.signatures[0]),
        "https://www.postgresql.org/docs/19/functions-string.html#FUNCTIONS-STRING-SQL"
    );
}

#[test]
fn each_catalog_links_the_manual_its_header_names() {
    for (text, dialect, name) in [
        (
            include_str!("../functions/postgres.txt"),
            Dialect::POSTGRES,
            "upper",
        ),
        (
            include_str!("../functions/mysql.txt"),
            Dialect::MYSQL,
            "lpad",
        ),
        (
            include_str!("../functions/sqlite.txt"),
            Dialect::Sqlite,
            "upper",
        ),
        (
            include_str!("../functions/duckdb.txt"),
            Dialect::Other("duckdb"),
            "upper",
        ),
    ] {
        let base = (text.lines())
            .find_map(|line| line.strip_prefix("# docs: "))
            .expect("docs header");
        let signature = &signatures(dialect, name)[0];
        assert!(signature.url().starts_with(base), "{}", signature.url());
    }
}

fn versioned(
    dialect: &str,
    versions: sqlty_sql::analyzer::Versions,
) -> sqlty_sql::analyzer::Schema {
    use sqlty_sql::analyzer::{load_schema_with_skipped, Databases, SchemaData, DEFAULT};

    let (schema, _) = load_schema_with_skipped("", dialect);
    SchemaData::with_databases(
        &schema,
        Databases {
            name: DEFAULT.to_string(),
            absent: true,
            others: Vec::new(),
            versions: vec![(DEFAULT.to_string(), versions)],
        },
    )
}

#[test]
fn a_link_names_the_oldest_allowed_version_the_vendor_publishes() {
    use sqlty_sql::analyzer::signature_help;

    let link = |dialect: &str, call: &str, spec: &str| {
        let schema = versioned(dialect, spec.parse().expect("specifier"));
        let sql = format!("SELECT {call}");
        let at = sql.find('(').expect("call") + 1;
        let help = signature_help(&sql, at, dialect, Some(&schema)).expect("help");
        help.url(&help.signatures[0])
    };
    let pg = |call: &str, spec: &str| link("postgres", call, spec);
    assert_eq!(
        pg("upper('a')", ">=12"),
        "https://www.postgresql.org/docs/14/functions-string.html#FUNCTIONS-STRING-SQL"
    );
    assert_eq!(
        pg("upper('a')", ">=16.2"),
        "https://www.postgresql.org/docs/16/functions-string.html#FUNCTIONS-STRING-SQL"
    );
    assert_eq!(
        pg("upper('a')", ">=25"),
        "https://www.postgresql.org/docs/19/functions-string.html#FUNCTIONS-STRING-SQL"
    );
    assert!(pg("uuidv7()", ">=16").starts_with("https://www.postgresql.org/docs/18/"));
    let mysql = |spec: &str| link("mysql", "lpad('a', 2, 'b')", spec);
    assert!(mysql(">=8.0.35").starts_with("https://dev.mysql.com/doc/refman/8.0/en/"));
    assert!(mysql(">=8.3").starts_with("https://dev.mysql.com/doc/refman/8.0/en/"));
    assert!(mysql(">=9").starts_with("https://dev.mysql.com/doc/refman/8.4/en/"));
    assert!(link("sqlite", "upper('a')", ">=3.40").starts_with("https://www.sqlite.org/"));
    assert!(link("duckdb", "upper('a')", ">=1.1")
        .starts_with("https://duckdb.org/docs/2.0/sql/functions/"));
}

#[test]
fn a_rule_links_its_page_in_the_manual_or_its_own_url() {
    use sqlty_sql::analyzer::{explain_select, load_schema_with_skipped};

    let docs = |sql: &str, dialect: &str, schema: &sqlty_sql::analyzer::Schema| {
        let columns = explain_select(sql, dialect, Some(schema)).expect("columns");
        columns[0].type_rule.expect("rule").docs().expect("docs")
    };
    assert_eq!(
        docs(
            "SELECT 1 / 2 AS q",
            "clickhouse",
            &versioned("clickhouse", ">=24".parse().expect("specifier"))
        ),
        "https://clickhouse.com/docs/sql-reference/functions/arithmetic-functions#divide"
    );
    let (vectors, _) = load_schema_with_skipped(
        "CREATE EXTENSION vector; CREATE TABLE t (v vector(3) NOT NULL)",
        "postgres",
    );
    assert_eq!(
        docs("SELECT v <-> v AS d FROM t", "postgres", &vectors),
        "https://github.com/pgvector/pgvector#vector-operators"
    );
    for (dialect, sql, base) in [
        (
            "mariadb",
            "SELECT uuid_v7() AS u",
            "https://mariadb.com/docs/server/reference/",
        ),
        (
            "cockroachdb",
            "SELECT a / a AS h FROM t",
            "https://docs.cockroachlabs.com/docs/v26.4/",
        ),
    ] {
        let (schema, _) = load_schema_with_skipped("CREATE TABLE t (a INT)", dialect);
        assert!(docs(sql, dialect, &schema).starts_with(base), "{dialect}");
    }
}
