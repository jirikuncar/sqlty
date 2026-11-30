//! Cases the editor fuzz properties (`rust/fuzz/tests/properties/editor.rs`) found.

use sqlty_sql::analyzer::{
    complete, definition, hover, load_schema_with_skipped, CandidateKind, Definition,
};
use sqlty_sql::highlight::{highlight, Highlight};

const SCHEMA: &str = "CREATE TABLE users (id INT, name TEXT, email TEXT);
CREATE TABLE orders (id INT, user_id INT, total INT);
CREATE TABLE \"Order\" (id INT, total INT);
CREATE TABLE \"Line\" (id INT, qty INT);
CREATE SCHEMA app;
CREATE TABLE app.status (
  status INT
);";

/// The `|` of `sql` taken out, and its offset.
fn cursor(sql: &str) -> (String, usize) {
    (sql.replacen('|', "", 1), sql.find('|').unwrap_or_default())
}

/// The names completed at `|`, keywords left out.
fn labels(sql: &str) -> Vec<String> {
    let (sql, at) = cursor(sql);
    let (schema, _) = load_schema_with_skipped(SCHEMA, "postgres");
    complete(&sql, at, "postgres", Some(&schema), 50)
        .candidates
        .into_iter()
        .filter(|c| c.kind != CandidateKind::Keyword)
        .map(|c| c.label)
        .collect()
}

fn defined(sql: &str) -> Option<String> {
    let (sql, at) = cursor(sql);
    let (schema, _) = load_schema_with_skipped(SCHEMA, "postgres");
    Some(
        match definition(&sql, at, "postgres", Some(&schema), Some(SCHEMA))? {
            Definition::Query(range) => format!("query {}", &sql[range]),
            Definition::Schema(range) => {
                let line = SCHEMA[..range.start].matches('\n').count() + 1;
                format!("schema {line} {}", &SCHEMA[range])
            }
        },
    )
}

#[test]
fn keywords_that_name_functions_are_functions_when_called() {
    let sql = "SELECT left(name, 1), right(name, 1), replace(name, 'a', 'b') FROM users u LEFT JOIN orders o ON true";
    let (schema, _) = load_schema_with_skipped(SCHEMA, "postgres");
    let words: Vec<(&str, Highlight)> = highlight(sql, "postgres", Some(&schema))
        .into_iter()
        .map(|(range, kind)| (&sql[range], kind))
        .filter(|(word, _)| ["left", "right", "replace", "LEFT"].contains(word))
        .collect();
    let function = Highlight::Function { builtin: true };
    assert_eq!(
        words,
        [
            ("left", function),
            ("right", function),
            ("replace", function),
            ("LEFT", Highlight::Keyword)
        ]
    );
}

#[test]
fn completion_keeps_to_the_query_and_spelling_of_its_names() {
    assert_eq!(
        [
            labels("WITH named AS (SELECT |\"name\" AS n FROM users) SELECT total FROM orders o"),
            labels("SELECT 1 AS \"LINE\", | FROM \"Order\" JOIN \"Line\" ON true"),
            // A stray `)` closes nothing.
            labels(") WITH RECURSIVE totals (amount) AS (SELECT total FROM orders), kept AS NOT MATERIALIZED (SELECT 1) SELECT * FROM |")
                .into_iter()
                .filter(|label| ["kept", "totals"].contains(&label.as_str()))
                .collect(),
        ],
        [
            vec!["email", "id", "name"],
            vec!["\"Line\".id", "\"Line\".qty", "\"Order\".id", "\"Order\".total"],
            vec!["kept", "totals"],
        ]
    );
}

#[test]
fn hover_keeps_the_case_of_a_quoted_qualifier() {
    let (sql, at) = cursor("SELECT x FROM (SELECT |\"Order\".total AS x FROM \"Order\") AS o");
    let (schema, _) = load_schema_with_skipped(SCHEMA, "postgres");
    let found = hover(&sql, at, "postgres", Some(&schema)).map(|h| h.contents);
    assert!(
        found
            .as_deref()
            .is_some_and(|text| text.starts_with("Relation `\"Order\"`")),
        "{found:?}"
    );
}

#[test]
fn definition_goes_to_the_name_in_scope() {
    let found = [
        "SELECT 1 FROM (SELECT o.id FROM users o) AS a, (SELECT o.|user_id FROM orders o) AS b",
        "WITH t AS (SELECT id FROM users) SELECT coalesce(total, |total) FROM orders",
        "SELECT o.total FROM orders o JOIN (SELECT |id FROM users) AS u ON true",
        "SELECT s.|status FROM app.status s",
        "SELECT |qty FROM \"Line\"",
        "SELECT order.|total FROM \"Order\"",
        "SELECT 1 FROM (SELECT coalesce(o.|user_id, 0) FROM orders o) AS a",
        "SELECT |total FROM orders o JOIN (SELECT total FROM orders) t ON true",
    ]
    .map(defined);
    assert_eq!(
        found.map(Option::unwrap_or_default),
        [
            "schema 2 user_id",
            "schema 2 total",
            "schema 1 id",
            "schema 7 status",
            "schema 4 qty",
            "",
            "schema 2 user_id",
            "schema 2 total",
        ]
    );
}
