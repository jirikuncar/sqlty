//! The compiled driver table, through the public lookups.

use sqlty_drivers::{all, find, function, go_json, Behaviour, Language, Placeholders};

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
