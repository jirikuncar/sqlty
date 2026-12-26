//! The compiled driver table, through the public lookups.

use sqlty_drivers::{
    all, baseline, by_dialect, composer, find, function, go_json, valued, Behaviour, Language, On,
    Placeholders,
};

#[test]
fn each_driver_is_found_by_its_language_and_name() {
    for driver in all() {
        assert_eq!(
            find(driver.language, driver.name).map(|d| d.id),
            Some(driver.id)
        );
    }
    assert!(find(Language::Go, "psycopg").is_none());
}

#[test]
fn a_driver_reads_its_own_types_only_in_its_dialects() {
    let asyncpg = find(Language::Python, "asyncpg").expect("asyncpg is defined");
    assert!(asyncpg.serves("postgres"));
    assert!(!asyncpg.serves("mysql"));
    assert!(asyncpg.reads().any(|read| read == ("JSONB", "str")));
}

#[test]
fn text_is_refused_for_strict_types_and_their_generics() {
    let asyncpg = find(Language::Python, "asyncpg").expect("asyncpg is defined");
    assert!(asyncpg.refuses_text_for("int"));
    assert!(asyncpg.refuses_text_for("list[str]"));
    assert!(!asyncpg.refuses_text_for("str"));
    let psycopg = find(Language::Python, "psycopg").expect("psycopg is defined");
    assert!(!psycopg.refuses_text_for("int"));
}

#[test]
fn a_driver_sends_a_type_of_its_own_or_encodes_the_inferred_one() {
    let psycopg = find(Language::Python, "psycopg").expect("psycopg is defined");
    assert_eq!(psycopg.sent_type("uuid.UUID"), Some("UUID"));
    assert_eq!(psycopg.sent_type("str"), None);
    assert!(!psycopg.encodes_inferred());
    let asyncpg = find(Language::Python, "asyncpg").expect("asyncpg is defined");
    assert_eq!(asyncpg.sent_type("uuid.UUID"), None);
    assert!(asyncpg.encodes_inferred());
}

#[test]
fn placeholders_and_dialects_are_read_in_any_spelling() {
    let django = find(Language::Python, "django").expect("django is defined");
    assert_eq!(django.placeholders("SQLite"), Placeholders::PercentOrNative);
    assert_eq!(django.placeholders("postgresql"), Placeholders::Percent);
    assert!(django.serves("PostgreSQL"));
    let sqlite3 = find(Language::Python, "sqlite3").expect("sqlite3 is defined");
    assert_eq!(sqlite3.placeholders("sqlite"), Placeholders::Native);
}

#[test]
fn a_behaviour_is_the_driver_s_or_the_call_s() {
    let rustmy = find(Language::Python, "rustmy").expect("rustmy is defined");
    let scalar = rustmy
        .calls
        .iter()
        .find(|call| call.id == "python.rustmy.helper-scalar")
        .expect("scalar is defined");
    assert!(rustmy.does(Behaviour::LoneValue, None));
    assert!(!rustmy.does(Behaviour::TypeForm, None));
    assert!(rustmy.does(Behaviour::TypeForm, Some(scalar)));
}

#[test]
fn a_helper_function_is_found_with_its_driver() {
    let (driver, call) =
        function(Language::Python, "sqlty.drivers.asyncpg.fetch").expect("fetch is defined");
    assert_eq!(
        (driver.name, call.query, call.builds_rows),
        ("asyncpg", 1, true)
    );
    assert!(function(Language::Go, "sqlty.drivers.asyncpg.fetch").is_none());
}

#[test]
fn go_definitions_are_json_for_the_analyzer() {
    let json = go_json();
    assert!(json.starts_with(r#"{"drivers":["#));
    assert!(json.contains(r#""name":"sqlx""#));
    assert!(!json.contains("psycopg"));
}

#[test]
fn values_are_found_by_sql_name_before_kind() {
    let pg = find(Language::TypeScript, "pg").expect("pg is defined");
    assert_eq!(pg.read("postgres", "INT8", Some("int64")), None);
    assert_eq!(
        pg.read("postgres", "INT4", Some("int32")),
        Some(&["number"][..])
    );
    assert_eq!(pg.array("postgres", "NUMERIC"), Some(&["number"][..]));
    assert_eq!(pg.binds("postgres", "INT4"), None);
    assert_eq!((pg.class("int"), pg.otherwise()), (None, None));
    let sqlite = find(Language::Go, "sqlite3").expect("sqlite3 is defined");
    assert_eq!(
        sqlite.binds("sqlite", "BOOLEAN"),
        Some(&["int64", "int"][..])
    );
    let better = find(Language::TypeScript, "better-sqlite3").expect("defined");
    assert_eq!(
        (better.class("int"), better.otherwise()),
        (Some("number"), Some("unknown"))
    );
}

#[test]
fn a_dialect_gets_its_default_driver_or_postgres_s() {
    let name = |language, dialect| by_dialect(language, dialect).map(|d| d.name);
    assert_eq!(name(Language::TypeScript, "postgres"), Some("postgres"));
    assert_eq!(name(Language::TypeScript, "sqlite"), Some("better-sqlite3"));
    assert_eq!(name(Language::Go, "snowflake"), Some("pgx"));
    let vendor = |dialect| {
        [Language::Python, Language::TypeScript, Language::Go].map(|host| name(host, dialect))
    };
    assert_eq!(vendor("mariadb"), vendor("mysql"));
    assert_eq!(vendor("cockroachdb"), vendor("postgres"));
    assert_eq!(
        baseline(Language::Python, "mariadb", "TIME"),
        Some("datetime.timedelta")
    );
    let rustmy = find(Language::Python, "rustmy").expect("rustmy is defined");
    assert!(rustmy.serves("mariadb") && !rustmy.serves("cockroachdb"));
    assert_eq!(name(Language::Python, "postgres"), Some("psycopg"));
    assert!(valued(Language::Go).all(|driver| !driver.values.is_empty()));
    assert_eq!(
        find(Language::TypeScript, "postgres").map(|d| d.title),
        Some("postgres.js")
    );
}

#[test]
fn a_reference_driver_overrides_only_the_types_it_loads_differently() {
    assert_eq!(baseline(Language::Python, "sqlite", "DATE"), Some("str"));
    assert_eq!(baseline(Language::Python, "sqlite", "INTEGER"), None);
    assert_eq!(baseline(Language::Python, "duckdb", "DATE"), None);
}

#[test]
fn one_driver_composes_python_queries() {
    assert_eq!(
        composer(Language::Python).map(|d| (d.package, d.composes)),
        Some(("psycopg", Some("psycopg.sql")))
    );
    assert!(composer(Language::Go).is_none());
}

#[test]
fn only_an_attribute_call_names_its_attribute() {
    assert_eq!(On::Attribute("objects").attribute(), Some("objects"));
    assert_eq!(
        (On::Receiver.attribute(), On::Any.attribute()),
        (None, None)
    );
}

#[test]
fn a_dialect_and_a_computed_value_change_what_a_type_loads_as() {
    let prisma = find(Language::TypeScript, "prisma").expect("it is defined");
    let mixed: &[&str] = &["number | bigint"];
    for (dialect, sql, kind, read, computed) in [
        ("postgres", "BOOLEAN", "bool", "boolean", None),
        ("mysql", "BOOLEAN", "bool", "number", Some(mixed)),
        ("mysql", "INT", "int32", "number", Some(mixed)),
        ("mysql", "BIGINT", "int64", "bigint", None),
    ] {
        let found = prisma.read(dialect, sql, Some(kind));
        assert_eq!(found, Some(&[read][..]), "{dialect} {sql}");
        assert_eq!(prisma.computed(dialect, &[sql, kind]), computed, "{sql}");
    }
}

#[test]
fn a_type_is_unreadable_by_its_name_or_its_elements() {
    let prisma = find(Language::TypeScript, "prisma").expect("it is defined");
    for (dialect, sql, expected) in [
        ("postgres", "INTERVAL", true),
        ("postgres", "ARRAY<INTERVAL>", true),
        ("postgres", "ARRAY<ARRAY<INT>>", true),
        ("postgres", "ARRAY<TIMETZ>", true),
        ("postgres", "TIMETZ", false),
        ("mysql", "INTERVAL", false),
    ] {
        assert_eq!(prisma.unreadable(dialect, sql), expected, "{dialect} {sql}");
    }
}

#[test]
fn a_codec_decodes_the_types_its_table_names() {
    let prisma = find(Language::TypeScript, "prisma-8").expect("it is defined");
    assert_eq!(prisma.codec("BIGINT", Some("int64")), Some("pg/int8@1"));
    assert_eq!(prisma.codec("JSON", Some("json")), Some("pg/json@1"));
    assert_eq!(prisma.codec("HSTORE", None), None);
    let decodes = |name: &str, sql: &str, kind| prisma.decodes(name, sql, Some(kind));
    assert_eq!(decodes("pg/int4@1", "INT", "int32"), Some(true));
    assert_eq!(decodes("pg/int4@1", "BIGINT", "int64"), Some(false));
    assert_eq!(decodes("pg/timetz@1", "TIMETZ", "time"), Some(true));
    assert_eq!(decodes("app/own@1", "INT", "int32"), None);
}
