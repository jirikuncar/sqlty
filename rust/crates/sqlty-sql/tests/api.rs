//! The analyzer's entry points besides the per-query reads of `diagnostics.rs`.

use sqlty_sql::analyzer::{self, TypeOverrides};
use sqlty_sql::Dialect;

#[test]
fn statements_split_on_semicolons_outside_quotes() {
    let sql = "SELECT 1; -- two\nSELECT 'a;b';";
    let ranges = analyzer::statement_ranges(sql, "mysql");
    let texts: Vec<&str> = ranges.iter().map(|range| &sql[range.clone()]).collect();
    assert_eq!(texts, ["SELECT 1", "SELECT 'a;b'"]);
}

#[test]
fn parse_errors_say_why() {
    assert_eq!(analyzer::parse_error("SELECT 1", "postgres"), None);
    let error = analyzer::parse_error("SELECT FROM WHERE (", "postgres").unwrap_or_default();
    assert!(error.starts_with("Expected"), "{error}");
    let deep = format!("SELECT 1{}", " + 1".repeat(1100));
    let error = analyzer::parse_error(&deep, "postgres").unwrap_or_default();
    assert!(error.contains("nest"), "{error}");
}

#[test]
fn each_statement_of_a_string_is_read() {
    let owned = "ALTER SEQUENCE s OWNED BY t.id";
    let deep = format!("SELECT 1; SELECT 1{}; {owned}", " + 1".repeat(1100));
    for (sql, dialect, reason) in [
        (&*format!("SELECT 1; {owned}"), "postgres", ""),
        (&*format!("{owned}; SELECT 1"), "postgres", ""),
        (&*format!("SELECT ?; {owned}"), "postgres", ""),
        (
            "CREATE FUNCTION f(a int) RETURNS int ROWS 1 AS $$ $$",
            "postgres",
            "",
        ),
        ("SELECT (1; 2)", "postgres", "Expected"),
        ("SELECT 1; SELEC 1", "mysql", "found: SELEC"),
        ("CREATE TABLE t SELECT 1 1", "mysql", "found: 1"),
        ("ANALYZE FORMAT=JSON SELECT 1", "mariadb", "found: "),
        ("ALTER TABLE t DISCARD TABLESPACE", "mysql", ""),
        ("SELECT 1; SELEC ?", "postgres", "found: SELEC"),
        ("SELECT ?; SELEC 1", "postgres", "found: SELEC"),
        ("SELECT 1; SELECT ?; SELEC ?", "postgres", "found: SELEC"),
        ("SELECT a ? 'b'; SELEC 1", "postgres", "found: SELEC"),
        ("CREATE VIEW v AS (SELECT 1 1)", "postgres", "found: 1"),
        ("SELECT 'a '\n'b' 'c'", "postgres", "found: 'c'"),
        (&*deep, "postgres", "nest"),
    ] {
        let error = analyzer::parse_error(sql, dialect).unwrap_or_default();
        assert!(error.contains(reason), "{sql}: {error}");
        assert_eq!(error.is_empty(), reason.is_empty(), "{sql}: {error}");
    }
}

#[test]
fn literals_on_two_lines_are_one() {
    for (sql, columns) in [
        ("SELECT 'a '\n'b'", 1),
        ("SELECT 'a ' -- c\n \t'b'\n'c', 1", 2),
    ] {
        let read = analyzer::analyze_query(sql, "postgres", None).0;
        assert_eq!(read.map(|read| read.len()), Some(columns), "{sql}");
    }
}

#[test]
fn a_long_chain_of_set_operations_is_refused_without_overflowing() {
    let chain = vec!["SELECT 1"; 10_000].join(" UNION ");
    let (columns, params) = analyzer::analyze_query(&chain, "postgres", None);
    assert!(columns.is_none() && params.is_none());
    let error = analyzer::parse_error(&chain, "postgres").unwrap_or_default();
    assert!(error.contains("set operations"), "{error}");
    for nested in [
        format!("SELECT ({chain})"),
        format!("SELECT * FROM ({chain}) t"),
        format!("SELECT 1 WHERE 1 IN ({chain})"),
    ] {
        assert!(analyzer::analyze_query(&nested, "postgres", None)
            .0
            .is_none());
    }
    let mut stacked = vec!["SELECT 1"; 500].join(" UNION ");
    for _ in 0..20 {
        stacked = format!(
            "({stacked}) UNION {}",
            vec!["SELECT 1"; 500].join(" UNION ")
        );
    }
    let error = analyzer::parse_error(&stacked, "postgres").unwrap_or_default();
    assert!(error.contains("set operations"), "{error}");
    let accepted = vec!["SELECT 1"; 1001].join(" UNION ");
    assert!(analyzer::analyze_query(&accepted, "postgres", None)
        .0
        .is_some());
}

#[test]
fn a_long_chain_of_operators_is_refused_without_overflowing() {
    for next in [" + 1", "::int", " IS NULL", " IN (1)", " BETWEEN 1 AND 2"] {
        let chain = format!("1{}", next.repeat(10_000));
        let error = |sql: &str| analyzer::parse_error(sql, "postgres").unwrap_or_default();
        let deep = error(&format!("SELECT * FROM (SELECT 1 WHERE f({chain})) t"));
        assert!(deep.contains("nest"), "{next}: {deep}");
        let broken = error(&format!("SELECT {chain} )"));
        assert!(broken.starts_with("Expected"), "{next}: {broken}");
    }
}

#[test]
fn a_long_default_before_a_function_hint_does_not_overflow() {
    let chain = format!("1{}", " + 1".repeat(40_000));
    let function = |value: &str| {
        format!("CREATE FUNCTION f(a INT DEFAULT {value}) RETURNS INT LANGUAGE sql COST 10 AS $$ SELECT 1 $$")
    };
    let typed = |value: &str| {
        let schema = analyzer::load_schema_with_skipped(&function(value), "postgres").0;
        let columns = analyzer::analyze_query("SELECT f()", "postgres", Some(&schema)).0;
        columns.unwrap_or_default()[0].python_type.clone()
    };
    assert_eq!(typed("1").as_deref(), Some("int"));
    assert_eq!(typed(&chain), None);
}

#[test]
fn sql_longer_than_the_limit_is_not_parsed() {
    let long = |letters: usize| format!("SELECT '{}'", "a".repeat(letters));
    assert_eq!(analyzer::parse_error(&long(7 << 20), "postgres"), None);
    let error = analyzer::parse_error(&long(8 << 20), "postgres");
    assert_eq!(error.as_deref(), Some("SQL is longer than 8 MiB"));
}

#[test]
fn a_composite_type_lists_its_fields() {
    let schema =
        analyzer::load_schema_with_skipped("CREATE TYPE pair AS (a INT, b TEXT)", "postgres").0;
    let fields = analyzer::composite_columns("PAIR", "postgres", &schema).unwrap_or_default();
    let fields: Vec<String> = fields
        .iter()
        .map(|c| format!("{}: {}", c.name, c.display_type().unwrap_or_default()))
        .collect();
    assert_eq!(fields, ["a: int | None", "b: str | None"]);
    assert!(analyzer::composite_columns("nope", "postgres", &schema).is_none());
}

#[test]
fn an_entry_types_a_long_chain_of_foreign_keys() {
    let types = [("t0.id".to_string(), "app.Id".to_string())];
    let overrides = TypeOverrides::new(&types, "postgres").unwrap_or_else(|e| panic!("{e}"));
    let tables: String = (1..2000)
        .rev()
        .map(|n| {
            format!(
                "CREATE TABLE t{n} (id INT PRIMARY KEY REFERENCES t{});",
                n - 1
            )
        })
        .chain(["CREATE TABLE t0 (id INT PRIMARY KEY);".to_string()])
        .collect();
    let schema = analyzer::load_schema_with_overrides(&tables, "postgres", overrides).0;
    let found = analyzer::infer_type("--sql\nSELECT id FROM t1999", "postgres", Some(&schema));
    assert_eq!(found.as_deref(), Some("tuple[app.Id]"));
}

#[test]
fn an_entry_types_a_long_chain_of_referenced_columns() {
    let types = [("t1999.a".to_string(), "app.Id".to_string())];
    let overrides = TypeOverrides::new(&types, "postgres").unwrap_or_else(|e| panic!("{e}"));
    let tables: String = (1..2000)
        .map(|n| format!("CREATE TABLE t{n} (a INT REFERENCES t{} (a));", n - 1))
        .rev()
        .chain(["CREATE TABLE t0 (a INT NOT NULL);".to_string()])
        .collect();
    let schema = analyzer::load_schema_with_overrides(&tables, "postgres", overrides).0;
    let found = analyzer::infer_type("--sql\nSELECT a FROM t0", "postgres", Some(&schema));
    assert_eq!(found.as_deref(), Some("tuple[app.Id]"));
}

#[test]
fn an_entry_types_nothing_through_a_table_the_schema_lacks() {
    let types = [("a.x".to_string(), "app.Id".to_string())];
    let overrides = TypeOverrides::new(&types, "postgres").unwrap_or_else(|e| panic!("{e}"));
    let tables = "CREATE TABLE a (x INT NOT NULL REFERENCES gone (id));
        CREATE TABLE b (y INT NOT NULL REFERENCES missing (id));";
    let schema = analyzer::load_schema_with_overrides(tables, "postgres", overrides).0;
    let found = analyzer::infer_type("--sql\nSELECT x, y FROM a, b", "postgres", Some(&schema));
    assert_eq!(found.as_deref(), Some("tuple[app.Id, int]"));
}

#[test]
fn type_overrides_name_their_modules() {
    let types = [
        ("DATE".to_string(), "pendulum.Date".to_string()),
        ("t.a".to_string(), "money.types.Money | None".to_string()),
    ];
    let overrides = TypeOverrides::new(&types, "postgres").unwrap_or_else(|e| panic!("{e}"));
    let schema =
        analyzer::load_schema_with_overrides("CREATE TABLE t (a INT)", "postgres", overrides).0;
    assert_eq!(schema.type_modules(), ["money.types", "pendulum"]);
    assert!(schema.types_columns());
    let columns: Vec<&str> = schema.type_overrides().column_types().collect();
    assert_eq!(columns, ["money.types.Money"]);
    let bad = [("NOT A TYPE(".to_string(), "int".to_string())];
    let error = TypeOverrides::new(&bad, "postgres")
        .err()
        .unwrap_or_default();
    assert_eq!(error, "`NOT A TYPE(` is not a SQL type");
}

#[test]
fn a_type_is_configured_by_the_entry_it_comes_from() {
    let types = [
        ("UUID".to_string(), "app.Id".to_string()),
        ("t.a".to_string(), "app.Money".to_string()),
        ("t.b".to_string(), "int".to_string()),
    ];
    let overrides = TypeOverrides::new(&types, "postgres").unwrap_or_else(|e| panic!("{e}"));
    let configured = |sql_type: Option<&str>, python: Option<&'static str>| {
        overrides.configured(sql_type, python).map(str::to_string)
    };
    assert_eq!(
        configured(Some("UUID"), Some("app.Id")).as_deref(),
        Some("app.Id")
    );
    assert_eq!(configured(Some("UUID"), Some("uuid.UUID")), None);
    assert_eq!(
        configured(Some("INT"), Some("app.Money")).as_deref(),
        Some("app.Money")
    );
    assert_eq!(configured(Some("INT"), Some("int")), None);
    assert_eq!(configured(None, None), None);
}

#[test]
fn python_types_are_those_columns_take() {
    let types = analyzer::python_types();
    for python in [
        "int",
        "str",
        "decimal.Decimal",
        "typing.Any",
        "dict[str, str | None]",
    ] {
        assert!(types.contains(python), "{python}");
    }
    assert!(!types.contains("None]"));
}

const STDLIB: [&str; 18] = [
    "int",
    "float",
    "str",
    "bytes",
    "bool",
    "decimal.Decimal",
    "datetime.date",
    "datetime.time",
    "datetime.datetime",
    "datetime.timedelta",
    "uuid.UUID",
    "ipaddress.IPv4Address",
    "ipaddress.IPv6Address",
    "ipaddress.IPv4Interface",
    "ipaddress.IPv6Interface",
    "ipaddress.IPv4Network",
    "ipaddress.IPv6Network",
    "typing.Any",
];

fn well_formed(python: &str) -> bool {
    let mut members = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (at, c) in python.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '|' if depth == 0 => {
                members.push(python[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    members.push(python[start..].trim());
    if members.len() > 1 {
        let distinct: std::collections::BTreeSet<_> = members.iter().collect();
        return distinct.len() == members.len()
            && members.iter().all(|m| *m == "None" || well_formed(m));
    }
    if let Some((key, value)) = python
        .strip_prefix("dict[")
        .and_then(|rest| rest.strip_suffix(']'))
        .and_then(|pair| pair.split_once(", "))
    {
        return well_formed(key) && well_formed(value);
    }
    python
        .strip_prefix("tuple[")
        .and_then(|rest| rest.strip_suffix(", ...]"))
        .map_or_else(|| STDLIB.contains(&python), well_formed)
}

#[test]
fn every_python_type_is_well_formed() {
    for python in analyzer::python_types() {
        assert!(well_formed(python), "{python}");
    }
    assert!(!well_formed("int | int"));
    assert!(!well_formed("dict[str, Money]"));
    assert!(!well_formed("tuple[Money, ...]"));
    assert!(!well_formed("int | None | int"));
}

#[test]
fn result_stars_list_the_stars_that_shape_rows() {
    let stars = |sql: &str| analyzer::parse(sql, "postgres").result_stars();
    assert_eq!(
        stars("WITH c AS (SELECT * FROM t) SELECT c.* FROM c UNION (SELECT * FROM u)"),
        Some(vec![
            "WITH c AS (SELECT *)".to_string(),
            "SELECT c.*".to_string(),
            "SELECT *".to_string(),
        ])
    );
    assert_eq!(
        stars("INSERT INTO t SELECT 1 RETURNING *"),
        Some(vec!["RETURNING *".to_string()])
    );
    assert_eq!(
        stars("UPDATE t SET a = 1 RETURNING t.*"),
        Some(vec!["RETURNING t.*".to_string()])
    );
    assert_eq!(
        stars("WITH c AS (SELECT 1) DELETE FROM t RETURNING *"),
        Some(vec!["RETURNING *".to_string()])
    );
    assert_eq!(
        stars("MERGE INTO t USING u ON t.id = u.id WHEN MATCHED THEN DELETE RETURNING *"),
        Some(vec!["RETURNING *".to_string()])
    );
    assert_eq!(stars("VALUES (1)"), Some(vec![]));
    assert_eq!(stars("CREATE TABLE t (a INT)"), Some(vec![]));
    assert_eq!(stars("SELEC"), None);
}

#[test]
fn result_stars_leave_out_columns_the_query_names() {
    let read = |source: &str, dialect: &str| {
        let sql = format!("WITH s AS ({source}), r AS (SELECT s.* FROM s) SELECT 1 FROM r");
        let stars = analyzer::parse(&sql, dialect).result_stars();
        stars.unwrap_or_else(|| panic!("{sql} does not parse"))
    };
    let open = vec!["WITH r AS (SELECT s.*)".to_string()];
    for (source, dialect) in [
        ("SELECT id FROM t", "postgres"),
        ("(SELECT id FROM t)", "postgres"),
        ("SELECT id FROM t UNION ALL VALUES (1)", "postgres"),
        ("WITH S AS (SELECT 1 AS a) TABLE s", "duckdb"),
        (
            "MERGE INTO t USING u ON t.id = u.id WHEN MATCHED THEN DELETE RETURNING t.id",
            "postgres",
        ),
    ] {
        assert_eq!(read(source, dialect), Vec::<String>::new(), "{source}");
    }
    for (source, dialect) in [
        ("SELECT (t.address).* FROM t", "postgres"),
        ("SELECT id FROM t |> JOIN u ON true", "bigquery"),
        ("SELECT COLUMNS(*)::TEXT FROM t", "duckdb"),
        ("SELECT unnest(t) FROM t", "duckdb"),
        ("SELECT untuple(tuple(1, 2))", "clickhouse"),
        ("DELETE FROM t RETURNING (t.address).*", "postgres"),
        ("TABLE t", "duckdb"),
        ("TABLE a.t", "duckdb"),
        ("FROM t", "duckdb"),
    ] {
        assert_eq!(read(source, dialect), open, "{source}");
    }
}

#[test]
fn result_stars_look_under_pivots() {
    for (pivot, dialect) in [
        ("PIVOT (count(id) FOR name IN ('a', 'b'))", "duckdb"),
        ("UNPIVOT (v FOR n IN (id, name))", "bigquery"),
    ] {
        let sql = format!("SELECT id FROM (SELECT * FROM t) {pivot}");
        assert_eq!(
            analyzer::parse(&sql, dialect).result_stars(),
            Some(vec!["FROM (SELECT *)".to_string()]),
            "{sql}"
        );
    }
}

#[test]
fn result_stars_know_recursion_without_the_keyword() {
    let sql = "WITH r AS (SELECT 1 AS n UNION ALL SELECT r.* FROM r WHERE n < 3) SELECT n FROM r";
    let stars = |dialect: &str| analyzer::parse(sql, dialect).result_stars();
    for dialect in ["sqlite", "mssql", "oracle"] {
        assert_eq!(stars(dialect), Some(vec![]), "{dialect}");
    }
    assert_eq!(
        stars("postgres"),
        Some(vec!["WITH r AS (SELECT r.*)".to_string()])
    );
}

#[test]
fn result_stars_read_each_name_from_its_own_scope() {
    let stars = |sql: &str| {
        analyzer::parse(sql, "postgres")
            .result_stars()
            .unwrap_or_default()
    };
    let named = |star: &str| vec![star.to_string()];
    assert_eq!(
        stars("WITH s AS (SELECT 1 AS a), q AS (SELECT * FROM public.s) SELECT 1 FROM q"),
        named("WITH q AS (SELECT *)")
    );
    assert_eq!(
        stars("WITH q AS (SELECT * FROM (SELECT 1 AS a)) SELECT 1 FROM q"),
        Vec::<String>::new()
    );
    assert_eq!(
        stars("WITH r AS (WITH s AS (SELECT 1 AS a) SELECT a FROM s), q AS (SELECT * FROM s) SELECT 1 FROM r, q"),
        named("WITH q AS (SELECT *)")
    );
    assert_eq!(
        stars(r#"WITH "S" AS (SELECT 1 AS a), q AS (SELECT * FROM S) SELECT 1 FROM q"#),
        named("WITH q AS (SELECT *)")
    );
    assert_eq!(
        stars("WITH s AS (SELECT 1 AS a), q AS (SELECT * FROM s(1)) SELECT 1 FROM q"),
        named("WITH q AS (SELECT *)")
    );
    assert_eq!(
        stars("WITH q AS (SELECT * FROM generate_series(1, 2)) SELECT 1 FROM q"),
        named("WITH q AS (SELECT *)")
    );
    assert_eq!(
        stars("WITH s AS (SELECT 1 AS a), q AS (SELECT x.* FROM s) SELECT 1 FROM q"),
        named("WITH q AS (SELECT x.*)")
    );
    let bigquery = "WITH s AS (SELECT 1 AS a), q AS (SELECT s.a[0].* FROM s) SELECT 1 FROM q";
    assert_eq!(
        analyzer::parse(bigquery, "bigquery").result_stars(),
        Some(named("WITH q AS (SELECT s.a[0].*)"))
    );
}

#[test]
fn duplicate_columns_name_their_projection_items() {
    let schema = analyzer::load_schema_with_skipped(
        "CREATE TABLE t (id INT, a INT); CREATE TABLE u (id INT)",
        "postgres",
    )
    .0;
    let duplicates = |names: &[&str], sql: &str| {
        analyzer::duplicate_columns(names, sql, "postgres", Some(&schema))
    };
    assert!(duplicates(&["id", "a"], "SELECT id, a FROM t").is_empty());
    assert_eq!(
        duplicates(&["id", "a", "id"], "SELECT * FROM t JOIN u ON u.id = t.id"),
        [
            "columns `t.id` and `u.id` are both named `id`, and a row mapped by name keeps only \
          the last: alias one, as in `u.id AS u_id`"
        ],
    );
    let suggested = |names: &[&str], sql: &str| {
        duplicates(names, sql)[0]
            .rsplit_once(" as in ")
            .map(|(_, tail)| tail.to_string())
    };
    assert_eq!(
        suggested(&["id", "id"], r#"SELECT t.id, "U".id FROM t, u AS "U""#).as_deref(),
        Some(r#"`"U".id AS "U_id"`"#)
    );
    assert_eq!(
        suggested(
            &["id", "id", "u_id"],
            "SELECT t.id, u.id, t.a AS u_id FROM t, u"
        )
        .as_deref(),
        Some("`u.id AS u_id_2`")
    );
    assert_eq!(
        duplicates(&["id", "id", "id"], "SELECT id, t.id, a AS id FROM t"),
        ["columns `id`, `t.id` and `a AS id` are all named `id`, and a row mapped by name keeps \
          only the last: alias one, as in `a AS id_3`"],
    );
    assert_eq!(
        duplicates(
            &["id", "id"],
            "INSERT INTO t (id) VALUES (1) RETURNING id, id"
        ),
        [
            "columns 1 and 2 are both named `id`, and a row mapped by name keeps only the last: \
          alias one, as in `id AS id_2`"
        ],
    );
    assert_eq!(
        duplicates(
            &["id", "id"],
            "WITH s AS (SELECT 1 AS id) SELECT *, id FROM s"
        ),
        [
            "columns 1 and 2 are both named `id`, and a row mapped by name keeps only the last: \
          alias one, as in `id AS id_2`"
        ],
    );
}

#[test]
fn expand_star_spells_out_the_columns() {
    let schema = analyzer::load_schema_with_skipped(
        "CREATE TABLE t (a INT NOT NULL, b TEXT); CREATE TABLE u (a INT)",
        "postgres",
    )
    .0;
    let expand = |sql: &str| analyzer::expand_star(sql, "postgres", Some(&schema));
    assert_eq!(
        expand("SELECT coalesce(t.b, 'x') AS c, t.* FROM t"),
        Some("SELECT coalesce(t.b, 'x') AS c, t.a::INT, t.b::TEXT FROM t".to_string())
    );
    for sql in [
        "WITH t AS (SELECT 1 AS z) SELECT * FROM t",
        "WITH c AS (SELECT 1 AS z) SELECT c.* FROM t, c",
        "WITH c AS (SELECT 1 AS z) SELECT * FROM t, c",
        "WITH c AS (SELECT 1 AS z) SELECT * FROM t, c x",
        "WITH u AS (SELECT 1 AS z) SELECT * FROM t, u x",
        "DELETE FROM t",
        "SELECT s.*, t.* FROM (SELECT 1 AS z) s, t",
        "SELECT * FROM public.t, other.t",
        "SELECT t.* FROM u AS \"T\", t",
    ] {
        assert_eq!(expand(sql), None, "{sql}");
    }
    assert_eq!(
        expand("SELECT u.* FROM generate_series(1, 2) g, u"),
        Some("SELECT u.a::INT FROM generate_series(1, 2) g, u".to_string())
    );
    assert_eq!(
        analyzer::expand_star("SELECT * FROM t", "postgres", None),
        None
    );
}

#[test]
fn too_many_columns_are_not_typed() {
    let items: Vec<String> = (0..5000).map(|i| format!("{i} AS c{i}")).collect();
    let sql = format!("SELECT {}", items.join(", "));
    let (columns, found) = analyzer::analyze_with_diagnostics(&sql, "postgres", None);
    let names: Vec<String> = columns
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["*"]);
    let messages: Vec<String> = found.into_iter().map(|d| d.message).collect();
    assert_eq!(messages, ["over 4096 result columns are not typed"]);
    let columns = analyzer::analyze_select(&sql, "postgres", None).unwrap_or_default();
    assert_eq!(columns.len(), 1);
}

#[test]
fn completions_qualify_columns_of_several_relations() {
    let schema = analyzer::load_schema_with_skipped(
        "CREATE TABLE t (a INT NOT NULL); CREATE TABLE u (b TEXT); CREATE VIEW v AS SELECT a FROM t",
        "postgres",
    )
    .0;
    let labels = |query: &str| -> Vec<String> {
        let cursor = query.find('|').unwrap_or_default();
        let query = query.replacen('|', "", 1);
        analyzer::complete(&query, cursor, "postgres", Some(&schema), 10)
            .candidates
            .into_iter()
            .filter(|c| c.kind == analyzer::CandidateKind::Column)
            .map(|c| c.label)
            .collect()
    };
    assert_eq!(labels("SELECT | FROM t, u"), ["t.a", "u.b"]);
    assert_eq!(labels("SELECT | FROM v, nope WHERE ("), ["a"]);
    assert_eq!(labels("SELECT | FROM t AS x(c), v AS w(d)"), ["w.d", "x.c"]);
}

#[test]
fn a_schema_loads_on_a_pool_as_on_one_thread() {
    let mut sql = String::from("CREATE VIEW early AS SELECT * FROM t1;\n");
    for i in 0..1000 {
        sql += &format!("CREATE TABLE t{i} (id int PRIMARY KEY, parent int REFERENCES t0 (id));\n");
    }
    sql += "CREATE TABLE broken (;\nCREATE TABLE late (x int);\n";
    sql += "CREATE SCHEMA s;\nSET search_path TO s;\nCREATE TABLE inner_t (y text);\nSET search_path TO public;";
    let read = || {
        let overrides = TypeOverrides::default();
        let (schema, skipped) = analyzer::load_schema_on_pool(&sql, "postgres", overrides);
        let columns = |table: &str| {
            let sql = format!("SELECT * FROM {table}");
            let columns = analyzer::analyze_select(&sql, "postgres", Some(&schema));
            let typed = columns.unwrap_or_default().into_iter();
            typed
                .map(|column| format!("{}:{}", column.name, column.sql_type.unwrap_or_default()))
                .collect::<Vec<_>>()
                .join(" ")
        };
        (
            skipped,
            ["public.t999", "public.early", "late", "s.inner_t"].map(columns),
        )
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(3)
        .build()
        .unwrap();
    let (skipped, tables) = pool.install(read);
    assert_eq!((skipped.clone(), tables.clone()), read());
    assert_eq!(skipped, [("table", "broken".to_string())]);
    assert_eq!(
        tables,
        ["id:INT parent:INT", "id:INT parent:INT", "x:INT", "y:TEXT"]
    );
}

#[test]
fn a_parameter_decides_nullability_only_where_it_reaches_a_column() {
    let schema = analyzer::load_schema_with_skipped(
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);",
        "postgres",
    )
    .0;
    let decides = |sql: &str| {
        analyzer::parse(sql, "postgres")
            .analyze_with_param_nulls(Some(&schema))
            .2
    };
    assert!(!decides("SELECT name FROM users WHERE id = %s"));
    assert!(!decides(
        "SELECT name FROM users WHERE coalesce(name, %s) IS NOT NULL"
    ));
    assert!(decides("SELECT %s::text AS name"));
    assert!(decides(
        "SELECT coalesce(name, %s) FROM users WHERE coalesce(name, %s) IS NOT NULL"
    ));
    assert!(decides(
        "UPDATE users SET name = %s WHERE id = 1 RETURNING name"
    ));
}

#[test]
fn schemas_that_extend_another_load_as_on_their_own() {
    let base = "CREATE SCHEMA s;\nSET search_path TO s;\nCREATE TABLE a (x int);\nCREATE VIEW v AS SELECT * FROM later;\n";
    let extended =
        format!("{base}\nCREATE TABLE later (y text);\nCREATE TABLE b (z int REFERENCES a (x));");
    let open = "CREATE TABLE m (x int)\n-- open";
    let merged = format!("{open}\n;CREATE TABLE n (y int);");
    let quoted = "CREATE TABLE q (x int);\nSELECT $x$ 1;\nSELECT 2;\nSELECT 3;\nSELECT 4;";
    let requoted = format!("{quoted}\n$x$;\nCREATE TABLE n (y int);");
    let columns: Vec<String> = (0..=4096).map(|i| format!("c{i} int")).collect();
    let limited = format!("CREATE TABLE wide ({});", columns.join(", "));
    let unlimited = format!("{limited}\nCREATE TABLE n (y int);");
    let schemas = [
        base, &extended, open, &merged, quoted, &requoted, &limited, &unlimited, "",
    ];
    let described = |(schema, skipped): (analyzer::Schema, Vec<analyzer::SkippedObject>)| {
        let columns = |table: &str| {
            let sql = format!("SELECT * FROM {table}");
            let columns = analyzer::analyze_select(&sql, "postgres", Some(&schema));
            columns
                .unwrap_or_default()
                .into_iter()
                .map(|column| format!("{}:{}", column.name, column.sql_type.unwrap_or_default()))
                .collect::<Vec<_>>()
                .join(" ")
        };
        (
            skipped,
            ["s.a", "s.v", "s.later", "s.b", "m", "n"].map(columns),
        )
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(3)
        .build()
        .unwrap();
    let together = pool
        .install(|| analyzer::load_schemas_on_pool(&schemas, "postgres", TypeOverrides::default()));
    let alone = schemas.map(|schema| {
        described(analyzer::load_schema_on_pool(
            schema,
            "postgres",
            TypeOverrides::default(),
        ))
    });
    assert_eq!(
        together.into_iter().map(described).collect::<Vec<_>>(),
        alone
    );
    assert_eq!(alone[1].1[1], "y:TEXT");
    assert_eq!(alone[3].1[5], "y:INT");
    assert_eq!(alone[5].1[5], "y:INT");
    assert_eq!(alone[7].0, [("limit", "public.wide".to_string())]);
}

#[test]
fn a_clickhouse_star_leaves_out_computed_columns() {
    let schema = analyzer::load_schema_with_skipped(
        "CREATE TABLE t (a Int32, b Int32 MATERIALIZED a + 1, c Int32 ALIAS a + 2,
            d Int32 EPHEMERAL, e Int32 DEFAULT 1) ENGINE = Memory",
        "clickhouse",
    )
    .0;
    assert_eq!(
        analyzer::parse("SELECT * FROM t", "clickhouse").star_columns(&schema),
        [(7, "a, e".to_string())]
    );
}

#[test]
fn a_bigquery_star_with_options_or_of_a_struct_is_kept() {
    let schema = analyzer::load_schema_with_skipped("CREATE TABLE t (id INT64)", "bigquery").0;
    let stars = |sql: &str| analyzer::parse(sql, "bigquery").star_columns(&schema);
    assert_eq!(stars("SELECT * FROM t"), [(7, "id".to_string())]);
    for kept in [
        "SELECT * EXCEPT (id) FROM t",
        "SELECT STRUCT(1 AS a).* FROM t",
    ] {
        assert_eq!(stars(kept), [], "{kept}");
    }
}

#[test]
fn star_columns_lists_what_each_select_list_star_stands_for() {
    const SCHEMA: &str = "CREATE TABLE users (id INT, \"order\" INT, team INT);
        CREATE TABLE teams (id INT); CREATE TABLE jobs (id INT, interval INT);
        CREATE TABLE steps (exists BOOL);";
    let schema = analyzer::load_schema_with_skipped(SCHEMA, "postgres").0;
    let written = |sql: &str| {
        let mut fixed = sql.to_string();
        let stars = analyzer::parse(sql, "postgres").star_columns(&schema);
        for (at, columns) in stars.into_iter().rev() {
            fixed.replace_range(at..=at, &columns);
        }
        fixed
    };
    for (sql, expected) in [
        (
            "SELECT /* * */ *, count(*) FROM users WHERE id = %s",
            "SELECT /* * */ id, \"order\", team, count(*) FROM users WHERE id = %s",
        ),
        (
            "SELECT 'é*', u.*, t . * FROM users u JOIN teams t ON t.id = u.team",
            "SELECT 'é*', u.id, u.\"order\", u.team, t . id FROM users u JOIN teams t ON t.id = u.team",
        ),
        (
            "SELECT * FROM users u JOIN teams t ON true",
            "SELECT u.id, u.\"order\", u.team, t.id FROM users u JOIN teams t ON true",
        ),
        (
            "SELECT * FROM jobs j, teams",
            "SELECT j.id, j.interval, teams.id FROM jobs j, teams",
        ),
        (
            "SELECT * FROM teams UNION SELECT * FROM teams",
            "SELECT id FROM teams UNION SELECT * FROM teams",
        ),
    ] {
        assert_eq!(written(sql), expected);
    }
    for kept in [
        "SELECT \"u\".* FROM users u",
        "SELECT public.users.* FROM public.users",
        "SELECT (u).* FROM users u",
        "SELECT * FROM users JOIN teams USING (id)",
        "SELECT * FROM (SELECT 1 AS z) s, teams",
        "SELECT * FROM missing",
        "(WITH users AS (SELECT 1 AS x) SELECT * FROM users) UNION SELECT 2",
        "WITH users AS (SELECT 1) SELECT * FROM users",
        "SELECT * FROM jobs",
        "SELECT * FROM steps",
        "DELETE FROM users RETURNING *",
        "SELECT 1",
    ] {
        assert_eq!(written(kept), kept);
    }
}

#[test]
fn placeholders_after_in_are_those_of_a_list() {
    for (sql, expected) in [
        ("SELECT 1 FROM t WHERE a IN $1", vec![(27, false)]),
        ("SELECT 1 FROM t WHERE a NOT IN\n$1", vec![(31, true)]),
        ("SELECT 1 FROM t WHERE a IN /* c */ $1", vec![]),
        ("SELECT position('a' IN $1)", vec![]),
        ("SELECT 'a IN $1' WHERE b = $2", vec![]),
    ] {
        let found = analyzer::placeholders_after_in(sql, Dialect::POSTGRES);
        assert_eq!(found, expected, "{sql}");
    }
}
