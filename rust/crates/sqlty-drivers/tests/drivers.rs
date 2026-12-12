//! The compiled driver table, through the public lookups.

use sqlty_drivers::{all, find, Language};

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
