//! The row type of each `CHECK` arm of the table a plain one-table `SELECT` reads.

use sqlty_sql::analyzer::{load_schema_with_skipped, parse, row_type};

const SCHEMA: &str = "
CREATE TABLE payments (id INT PRIMARY KEY, kind TEXT NOT NULL, card TEXT, iban TEXT,
    CHECK ((kind IN ('visa', 'amex') AND card IS NOT NULL AND iban IS NULL)
        OR (kind = 'iban' AND iban IS NOT NULL AND card IS NULL)));
CREATE TABLE codes (kind TEXT NOT NULL, note TEXT,
    CHECK ((kind IN ('a', 'b', 'c', 'd', 'e', 'f', 'g', 'h') AND note IS NULL) OR (kind = 'i' AND note IS NOT NULL)));
CREATE TABLE loose (kind TEXT NOT NULL, note TEXT, CHECK (kind = 'a' OR note IS NOT NULL));
CREATE TABLE users (id INT PRIMARY KEY, name TEXT);
";

#[rustfmt::skip]
const CASES: &[(&str, Option<&[&str]>)] = &[
    ("SELECT kind, card, iban FROM payments", Some(&["tuple[typing.Literal['visa'], str, None]", "tuple[typing.Literal['amex'], str, None]", "tuple[typing.Literal['iban'], None, str]"])),
    ("SELECT card, iban FROM payments ORDER BY id LIMIT 3", Some(&["tuple[str, None]", "tuple[None, str]"])),
    ("SELECT p.kind AS k, iban FROM payments p WHERE card IS NOT NULL", Some(&["tuple[typing.Literal['visa'], None]", "tuple[typing.Literal['amex'], None]"])),
    ("SELECT upper(kind), iban FROM payments", Some(&["tuple[str, None]", "tuple[str, str]"])),
    ("SELECT kind FROM payments WHERE card IS NOT NULL AND iban IS NOT NULL", None),
    ("SELECT kind FROM payments WHERE kind = 'iban'", None),
    ("SELECT kind, note FROM codes", None),
    ("SELECT note FROM loose", None),
    ("SELECT name FROM users", None),
    ("SELECT * FROM payments", None),
    ("SELECT DISTINCT kind FROM payments", None),
    ("SELECT count(*) FROM payments", None),
    ("SELECT row_number() OVER () FROM payments", None),
    ("SELECT a.kind FROM payments a JOIN payments b ON a.id = b.id", None),
    ("WITH p AS (SELECT kind FROM payments) SELECT kind FROM p", None),
    ("SELECT kind FROM payments UNION SELECT kind FROM payments", None),
    ("SELECT nope FROM payments", Some(&[])),
    ("DELETE FROM payments", None),
];

#[test]
fn each_arm_has_its_row_type() {
    let (schema, _) = load_schema_with_skipped(SCHEMA, "postgres");
    for (sql, expected) in CASES {
        let arms = parse(sql, "postgres").arm_columns(Some(&schema));
        let found: Option<Vec<String>> =
            arms.map(|arms| arms.iter().filter_map(|arm| row_type(arm)).collect());
        let expected =
            expected.map(|rows| rows.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert_eq!(found, expected, "{sql}");
    }
}
