use crate::support::*;
use sqlty_sql::analyzer::*;
fn project() -> Schema {
    let analytics = load_schema("CREATE TABLE events (n INTEGER NOT NULL)", "sqlite");
    SchemaData::with_databases(
        &load_schema("CREATE TABLE users (id TEXT NOT NULL)", "postgres"),
        Databases {
            name: DEFAULT.to_string(),
            absent: false,
            others: vec![
                ("analytics".to_string(), "sqlite", Some(analytics)),
                ("cache".to_string(), "mysql", None),
            ],
            versions: Vec::new(),
        },
    )
}

#[test]
fn the_first_line_names_the_database() {
    assert_eq!(
        database_name("--sql sqlty:db=analytics\nSELECT 1"),
        Some("analytics")
    );
    assert_eq!(
        database_name("--sql sqlty:db=a-b_1\\nSELECT 1"),
        Some("a-b_1")
    );
    assert_eq!(database_name("  -- sql sqlty:db=x\nSELECT 1"), Some("x"));
    assert_eq!(
        database_name("-- sqlty: db=x\n-- name: q\nSELECT 1"),
        Some("x")
    );
    assert_eq!(database_name("--sql\nSELECT 'sqlty:db=x'"), None);
    assert_eq!(database_name("--sql\\nSELECT 1 -- sqlty:db=x"), None);
    assert_eq!(database_name("SELECT 1 -- sqlty:db=x"), None);
    assert_eq!(database_name("--sql\n-- sqlty:db=x"), None);
    assert_eq!(database_name("\u{a0}--é sqlty:\ndb=x"), Some("x"));
    assert_eq!(database_name("--sql xsqlty:db=x"), None);
}

#[test]
fn a_query_is_read_against_the_database_it_names() {
    let schema = project();
    let infer = |sql| infer_type(sql, "postgres", Some(&*schema));
    assert_eq!(
        infer("--sql\nSELECT id FROM users").as_deref(),
        Some("tuple[str]")
    );
    assert_eq!(
        infer("--sql sqlty:db=analytics\nSELECT n FROM events").as_deref(),
        Some("tuple[int]")
    );
    assert_eq!(
        infer("--sql sqlty:db=default\nSELECT id FROM users").as_deref(),
        Some("tuple[str]")
    );
    let (dialect, routed) = route("--sql sqlty:db=cache\nSELECT 1", "postgres", Some(&*schema));
    let absent = routed.is_some_and(|schema| schema.absent() && schema.is_empty());
    assert_eq!((dialect, absent), ("mysql", true));
}

#[test]
fn an_unknown_name_is_read_against_the_schema_itself() {
    let schema = project();
    let sql = "--sql sqlty:db=analytic\nSELECT id FROM users";
    assert_eq!(route(sql, "postgres", Some(&*schema)).0, "postgres");
    assert_eq!(
        unknown_database(sql, Some(&*schema)).as_deref(),
        Some("database `analytic` is not configured; did you mean `analytics`?")
    );
    assert_eq!(
        unknown_database("--sql sqlty:db=cache\nSELECT 1", Some(&*schema)),
        None
    );
    assert_eq!(
        unknown_database("--sql sqlty:db=default\nSELECT 1", None),
        None
    );
    assert!(unknown_database("--sql sqlty:db=x\nSELECT 1", None).is_some());
}

#[test]
fn a_routed_schema_shares_its_tables() {
    let plain = load_schema("CREATE TABLE users (id TEXT NOT NULL)", "postgres");
    let routed = SchemaData::with_databases(&plain, Databases::default());
    assert!(routed.shares_data(&plain));
    assert!(plain.databases().is_none() && routed.databases().is_some());
}

fn versioned(own: &str, others: &[(&str, &'static str, &str)]) -> Schema {
    let mut versions = vec![(DEFAULT.to_string(), own.parse().expect("specifier"))];
    versions.extend(
        (others.iter()).map(|(name, _, spec)| (name.to_string(), spec.parse().expect("specifier"))),
    );
    SchemaData::with_databases(
        &load_schema("", "postgres"),
        Databases {
            name: DEFAULT.to_string(),
            absent: true,
            others: (others.iter())
                .map(|(name, dialect, _)| (name.to_string(), *dialect, None))
                .collect(),
            versions,
        },
    )
}

fn gaps(
    sql: &str,
    dialect: &str,
    database: Option<&str>,
    schema: Option<&SchemaData>,
) -> Vec<String> {
    let found = parse(sql, dialect).version_gaps(database, schema);
    assert!(found
        .iter()
        .all(|found| found.rule == sqlty_sql::diagnostics::Rule::UnsupportedSyntax));
    found.into_iter().map(|found| found.message).collect()
}

#[test]
fn syntax_the_oldest_version_lacks_is_reported() {
    let schema = versioned(">=14", &[]);
    let schema = Some(&*schema);
    let merge =
        "MERGE INTO t USING s ON t.id = s.id WHEN NOT MATCHED BY SOURCE THEN DELETE RETURNING t.id";
    assert_eq!(
        gaps(merge, "postgres", None, schema),
        [
            "`MERGE` needs PostgreSQL 15; this database allows >=14",
            "`WHEN NOT MATCHED BY SOURCE` needs PostgreSQL 17; this database allows >=14",
            "`MERGE ... RETURNING` needs PostgreSQL 17; this database allows >=14",
        ]
    );
    assert_eq!(
        gaps(
            "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE",
            "postgres",
            None,
            schema
        ),
        ["`MERGE` needs PostgreSQL 15; this database allows >=14"]
    );
    let json_table =
        "SELECT jt.x FROM JSON_TABLE('[]'::jsonb, '$[*]' COLUMNS (x INT PATH '$.x')) AS jt";
    assert_eq!(
        gaps(json_table, "postgres", None, schema),
        ["`JSON_TABLE` needs PostgreSQL 17; this database allows >=14"]
    );
    let found = parse(json_table, "postgres").version_gaps(None, schema);
    assert_eq!(found[0].span, None);
    for (sql, treatment) in [
        ("SELECT lag(1) IGNORE NULLS OVER () AS x", "IGNORE NULLS"),
        (
            "SELECT first_value(1) RESPECT NULLS OVER () AS x",
            "RESPECT NULLS",
        ),
    ] {
        assert_eq!(
            gaps(sql, "postgres", None, schema),
            [format!(
                "`{treatment}` needs PostgreSQL 19; this database allows >=14"
            )]
        );
    }
    let sql = "SELECT lag(1) IGNORE NULLS OVER () AS x";
    let found = parse(sql, "postgres").version_gaps(None, schema);
    assert_eq!(found[0].span.clone().map(|span| &sql[span]), Some("lag"));
    assert!(gaps(
        "SELECT count(*) FILTER (WHERE true) FROM t",
        "postgres",
        None,
        schema
    )
    .is_empty());
    assert!(gaps("SELEC 1", "postgres", None, schema).is_empty());
}

#[test]
fn a_query_is_gated_by_the_versions_of_its_database() {
    let schema = versioned(
        ">=16",
        &[("new", "postgres", ">=19"), ("lite", "sqlite", ">=3.35")],
    );
    let schema = Some(&*schema);
    let sql = "SELECT lag(1) IGNORE NULLS OVER () AS x";
    let gap = "`IGNORE NULLS` needs PostgreSQL 19; this database allows >=16";
    assert_eq!(gaps(sql, "postgres", None, schema), [gap]);
    assert_eq!(gaps(sql, "postgres", Some("missing"), schema), [gap]);
    assert!(gaps(sql, "postgres", Some("new"), schema).is_empty());
    assert!(gaps(sql, "sqlite", Some("lite"), schema).is_empty());
    assert!(gaps(sql, "postgres", None, None).is_empty());
    let plain = load_schema("", "postgres");
    assert!(gaps(sql, "postgres", None, Some(&*plain)).is_empty());
    let unversioned = SchemaData::with_databases(&plain, Databases::default());
    assert!(gaps(sql, "postgres", None, Some(&*unversioned)).is_empty());
}

#[test]
fn the_oldest_version_is_the_highest_lower_bound() {
    let lacks =
        |spec: &str, added: &[u32]| spec.parse::<Versions>().expect("specifier").lacks(added);
    assert!(lacks(">=14", &[15]));
    assert!(!lacks(">=15", &[15]));
    assert!(!lacks(">=15.0.0", &[15]));
    assert!(lacks(">16", &[17]));
    assert!(!lacks("==17.1", &[17]));
    assert!(!lacks(">=14, >=17", &[17]));
    assert!(!lacks(">=17, >=14", &[17]));
    assert!(!lacks("<18", &[19]));
    assert!(!lacks("<=18, !=17", &[19]));
    let spec: Versions = " >= 14 , < 18 ".parse().expect("specifier");
    assert_eq!(spec.to_string(), ">=14,<18");
    for invalid in ["", "16", ">=", "~=16", ">=16,", ">=1x", ">=16.-1", "=>16"] {
        let error = invalid.parse::<Versions>().expect_err(invalid);
        assert!(
            error.to_string().contains(&format!("got {invalid:?}")),
            "{error}"
        );
    }
}

#[test]
fn on_conflict_do_select_needs_postgres_19() {
    let sql = "INSERT INTO t (id) VALUES (1) ON CONFLICT (id) DO SELECT RETURNING id";
    let found = |spec: &str| gaps(sql, "postgres", None, Some(&*versioned(spec, &[])));
    assert_eq!(
        found(">=18"),
        ["`ON CONFLICT DO SELECT` needs PostgreSQL 19; this database allows >=18"]
    );
    assert!(found(">=19").is_empty());
    let update = "INSERT INTO t (id) VALUES (1) ON CONFLICT (id) DO UPDATE SET id = 2";
    assert!(gaps(update, "postgres", None, Some(&*versioned(">=18", &[]))).is_empty());
}

#[test]
fn returning_old_and_new_need_postgres_18() {
    let schema = versioned(">=17", &[]);
    let schema = Some(&*schema);
    let found = |sql: &str| gaps(sql, "postgres", None, schema);
    assert_eq!(
        found("UPDATE t SET x = 1 RETURNING public.t.x, old.x, s.*, NEW.*"),
        [
            "`RETURNING old` needs PostgreSQL 18; this database allows >=17",
            "`RETURNING new` needs PostgreSQL 18; this database allows >=17",
        ]
    );
    assert!(found("UPDATE t SET x = 1 RETURNING public.t.*, t.x").is_empty());
    assert!(gaps(
        "UPDATE t SET x = 1 RETURNING old.x",
        "postgres",
        None,
        Some(&*versioned(">=18", &[]))
    )
    .is_empty());
}

#[test]
fn functions_the_oldest_version_lacks_are_unknown() {
    let polyfill =
        "CREATE FUNCTION any_value(anyelement) RETURNS anyelement LANGUAGE sql AS 'SELECT $1'";
    let schema = SchemaData::with_databases(
        &load_schema(polyfill, "postgres"),
        Databases {
            name: DEFAULT.to_string(),
            absent: false,
            others: Vec::new(),
            versions: vec![(DEFAULT.to_string(), ">=14".parse().expect("specifier"))],
        },
    );
    let unknown = |sql: &str| {
        let found = parse(sql, "postgres").version_gaps(None, Some(&*schema));
        found
            .into_iter()
            .map(|found| {
                assert_eq!(found.rule, sqlty_sql::diagnostics::Rule::UnknownFunction);
                (found.message, found.span.map(|span| sql[span].to_string()))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        unknown("SELECT pg_catalog.REGEXP_COUNT('a', 'a'), to_bin(1)"),
        [
            (
                "function `regexp_count` needs PostgreSQL 15; this database allows >=14"
                    .to_string(),
                Some("pg_catalog.REGEXP_COUNT".to_string())
            ),
            (
                "function `to_bin` needs PostgreSQL 17; this database allows >=14".to_string(),
                Some("to_bin".to_string())
            ),
        ]
    );
    assert_eq!(
        unknown("SELECT * FROM pg_input_error_info('x', 'int')"),
        [(
            "function `pg_input_error_info` needs PostgreSQL 16; this database allows >=14"
                .to_string(),
            Some("pg_input_error_info".to_string())
        )]
    );
    assert_eq!(
        unknown("SELECT any_value(1), \"Regexp_Count\"('a', 'a'), app.to_bin(1), now()"),
        []
    );
}

#[test]
fn functions_a_later_allowed_version_removed_are_unknown() {
    let removed = |spec: &str, sql: &str| {
        let schema = versioned(spec, &[]);
        parse(sql, "postgres")
            .version_gaps(None, Some(&*schema))
            .into_iter()
            .map(|found| found.message)
            .collect::<Vec<_>>()
    };
    let message = |spec: &str| {
        vec![format!(
            "function `pg_stop_backup` was removed in PostgreSQL 15; this database allows {spec}"
        )]
    };
    let sql = "SELECT pg_stop_backup()";
    for spec in [">=14", "<16", "<=15", "==15", "<15.1", "<=15.0.1,<16"] {
        assert_eq!(removed(spec, sql), message(spec), "{spec}");
    }
    for spec in ["<15", "<=14.9", "==14.2", "<16,<15", "<=15,<15"] {
        assert_eq!(removed(spec, sql), Vec::<String>::new(), "{spec}");
    }
    let stand_in = SchemaData::with_databases(
        &load_schema(
            "CREATE FUNCTION pg_stop_backup() RETURNS pg_lsn LANGUAGE sql AS 'SELECT NULL'",
            "postgres",
        ),
        Databases {
            name: DEFAULT.to_string(),
            absent: false,
            others: Vec::new(),
            versions: vec![(DEFAULT.to_string(), ">=14".parse().expect("specifier"))],
        },
    );
    assert!(parse(sql, "postgres")
        .version_gaps(None, Some(&*stand_in))
        .is_empty());
    assert!(parse(sql, "sqlite")
        .version_gaps(None, Some(&*versioned(">=3.31", &[])))
        .is_empty());
}

#[test]
fn sqlite_gates_its_own_syntax() {
    let schema = SchemaData::with_databases(
        &load_schema("", "sqlite"),
        Databases {
            name: DEFAULT.to_string(),
            absent: true,
            others: Vec::new(),
            versions: vec![(DEFAULT.to_string(), ">=3.31".parse().expect("specifier"))],
        },
    );
    let found = |sql: &str| {
        let found = parse(sql, "sqlite").version_gaps(None, Some(&*schema));
        found
            .into_iter()
            .map(|found| (found.rule, found.message))
            .collect::<Vec<_>>()
    };
    let syntax = sqlty_sql::diagnostics::Rule::UnsupportedSyntax;
    assert_eq!(
        found("DELETE FROM t WHERE x ->> '$.a' = 1 RETURNING unixepoch()"),
        [
            (
                syntax,
                "`RETURNING` needs SQLite 3.35; this database allows >=3.31".to_string()
            ),
            (
                syntax,
                "`->>` needs SQLite 3.38; this database allows >=3.31".to_string()
            ),
            (
                sqlty_sql::diagnostics::Rule::UnknownFunction,
                "function `unixepoch` needs SQLite 3.38; this database allows >=3.31".to_string()
            ),
        ]
    );
    assert_eq!(found("SELECT lag(1) IGNORE NULLS OVER () AS x"), []);
    let needs = |what: &str, version: &str| {
        (
            syntax,
            format!("`{what}` needs SQLite {version}; this database allows >=3.31"),
        )
    };
    assert_eq!(
        found("UPDATE t SET x = 1 FROM u RIGHT OUTER JOIN v ON v.a = u.a WHERE t.x IS NOT DISTINCT FROM u.x"),
        [
            needs("UPDATE ... FROM", "3.33"),
            needs("RIGHT JOIN", "3.39"),
            needs("IS NOT DISTINCT FROM", "3.39"),
        ]
    );
    assert_eq!(
        found("SELECT 1 FROM t FULL JOIN u ON u.a = t.a WHERE t.x IS DISTINCT FROM 1"),
        [
            needs("FULL JOIN", "3.39"),
            needs("IS DISTINCT FROM", "3.39"),
        ]
    );
    assert_eq!(found("SELECT 1 FROM t LEFT JOIN u ON u.a = t.a"), []);
    for sql in [
        "UPDATE t SET x = 1 WHERE x = 2 RETURNING x",
        "INSERT INTO t (x) VALUES (1) RETURNING x",
    ] {
        assert_eq!(
            found(sql),
            [(
                syntax,
                "`RETURNING` needs SQLite 3.35; this database allows >=3.31".to_string()
            )]
        );
    }
    assert!(parse("SELECT x FROM t", "mysql")
        .version_gaps(None, Some(&*schema))
        .is_empty());
    let postgres = versioned(">=14", &[]);
    assert!(gaps("SELECT x -> 'a' FROM t", "postgres", None, Some(&*postgres)).is_empty());
    assert!(gaps(
        "UPDATE t SET x = 1 FROM u RIGHT JOIN v ON v.a = u.a WHERE t.x IS DISTINCT FROM u.x",
        "postgres",
        None,
        Some(&*postgres)
    )
    .is_empty());
}

#[test]
fn a_rule_newer_than_the_oldest_version_leaves_its_function_untyped_and_unexplained() {
    let sql = "SELECT json_arrayagg(1) AS a";
    let typed = |spec: &str| {
        let schema = SchemaData::with_databases(
            &load_schema("CREATE TABLE t (id INTEGER)", "postgres"),
            Databases {
                name: DEFAULT.to_string(),
                absent: false,
                others: Vec::new(),
                versions: vec![(DEFAULT.to_string(), spec.parse().expect("specifier"))],
            },
        );
        let (columns, found) = analyze_with_diagnostics(sql, "postgres", Some(&*schema));
        assert!(found
            .iter()
            .all(|found| found.rule != sqlty_sql::diagnostics::Rule::UnknownFunction));
        columns.expect("columns")[0].python_type.clone()
    };
    assert_eq!(typed(">=15"), None);
    assert!(typed(">=16").is_some());
}
