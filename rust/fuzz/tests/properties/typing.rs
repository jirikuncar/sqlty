//! The row and parameter types since 0.8.0: `SQL[X | None]` reported and fixed to `SQL[X]`,
//! and, with `SQLTY_PG_DSN`, a `Literal` parameter reported for exactly the values its
//! column rejects.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use proptest::prelude::*;
use regex::Regex;
use sqlty_sql::analyzer::Schema;

use crate::analyzer::SERVER;
use crate::draw::{check, Draw};
use crate::{engine, python};

const USERS: &str = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);";

static USERS_SCHEMA: LazyLock<Schema> = LazyLock::new(|| engine::schema(USERS, "postgres"));

const HEADER: &str = "import typing\nfrom typing import NamedTuple, Optional, Union\n\nfrom sqlty import SQL\n\n\nclass User(NamedTuple):\n    id: int\n    name: str\n\n\n";

/// Row types the query matches, and the spellings that add `None` to one.
const ROWS: [&str; 3] = ["User", "tuple[int, str]", "\"User\""];
const OPTIONAL: [&str; 7] = [
    "{} | None",
    "None | {}",
    "Optional[{}]",
    "typing.Optional[{}]",
    "Union[{}, None]",
    "Union[None, {}]",
    "typing.Union[{}, None]",
];

fn rows(d: &mut Draw<'_>) -> (String, String) {
    let row = d.pick(&ROWS).to_string();
    let spelled = if d.bool() {
        d.pick(&OPTIONAL).replace("{}", &row)
    } else {
        row.clone()
    };
    (row, spelled)
}

fn source(row: &str) -> String {
    format!("{HEADER}q = SQL[{row}](\"--sql\\nSELECT id, name FROM users\")\n")
}

#[test]
fn optional_rows_are_reported_and_fixed() {
    check(rows, |(row, spelled)| {
        let source = source(&spelled);
        let found = engine::check(&source, "postgres", &USERS_SCHEMA, None);
        let optional = found
            .iter()
            .filter(|(rule, _)| *rule == "optional-row")
            .count();
        prop_assert_eq!(
            optional,
            usize::from(row != spelled),
            "{:?}\n{}",
            found,
            source
        );
        let others: Vec<_> = found
            .iter()
            .filter(|(rule, _)| *rule != "optional-row")
            .collect();
        prop_assert!(others.is_empty(), "{:?}\n{}", others, source);
        let fixed = engine::fix(&source, "postgres", &USERS_SCHEMA);
        prop_assert_eq!(&fixed, &self::source(&row));
        if let Err(error) = python::run(&fixed) {
            return Err(TestCaseError::fail(format!("{error}\n{fixed}")));
        }
        Ok(())
    });
}

/// Column values a `Literal` may name, near misses among them.
const TEXTS: [&str; 7] = ["paid", "pending", "Paid", "paid ", " paid", "x", ""];
const INTEGERS: [&str; 7] = ["1", "2", "-1", "3", "0", "0x2", "-0"];

/// A column limited to a set of values, by `CHECK ... IN`, `CHECK ... =` or an enum.
#[derive(Debug)]
struct Limited {
    schema: String,
    text: bool,
}

fn limited(d: &mut Draw<'_>) -> Limited {
    let text = d.bool();
    let pool: Vec<String> = if text {
        TEXTS[..2]
            .iter()
            .chain(&["x"])
            .map(|v| format!("'{v}'"))
            .collect()
    } else {
        INTEGERS[..3].iter().map(ToString::to_string).collect()
    };
    let allowed = d.subset(&pool, 1, 3);
    let column = match (text, d.int(0, 2)) {
        (true, 0) => format!(
            "v {} NOT NULL CHECK (v IN ({}))",
            d.pick(&["TEXT", "VARCHAR(10)", "CHAR(8)"]),
            allowed.join(", ")
        ),
        (true, 1) => "v kind NOT NULL".to_string(),
        (_, 2) if allowed.len() == 1 => format!(
            "v {} NOT NULL CHECK (v = {})",
            if text { "TEXT" } else { "INTEGER" },
            allowed[0]
        ),
        _ if text => format!("v TEXT NOT NULL CHECK (v IN ({}))", allowed.join(", ")),
        _ => format!("v INTEGER NOT NULL CHECK (v IN ({}))", allowed.join(", ")),
    };
    let kind = if column.contains(" kind ") {
        format!("CREATE TYPE kind AS ENUM ({});\n", allowed.join(", "))
    } else {
        String::new()
    };
    Limited {
        schema: format!("{kind}CREATE TABLE limited (id INTEGER PRIMARY KEY, {column});"),
        text,
    }
}

/// An integer literal in decimal, as messages spell it: `0x2` is `2`, `-0` is `0`.
fn decimal(value: &str) -> String {
    let (sign, digits) = value
        .strip_prefix('-')
        .map_or(("", value), |rest| ("-", rest));
    match digits
        .strip_prefix("0x")
        .map(|hex| i64::from_str_radix(hex, 16))
    {
        Some(Ok(n)) => format!("{sign}{n}"),
        _ if digits == "0" => "0".into(),
        _ => value.into(),
    }
}

/// The values a message says the parameter never holds.
static NEVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"is never (.+)$").expect("a regex"));

fn never(message: &str) -> BTreeSet<String> {
    NEVER
        .captures(message)
        .map(|found| found[1].split(", ").map(String::from).collect())
        .unwrap_or_default()
}

#[test]
fn literal_parameters_are_reported_where_the_column_rejects_them() {
    let Some(server) = SERVER.as_ref() else {
        return eprintln!("literal_parameters_are_reported_where_the_column_rejects_them: set SQLTY_PG_DSN to compare with a server");
    };
    let case = |d: &mut Draw<'_>| {
        let column = limited(d);
        let pool: Vec<String> = if column.text {
            TEXTS.iter().map(|v| format!("'{v}'")).collect()
        } else {
            INTEGERS.iter().map(ToString::to_string).collect()
        };
        let literals = d.subset(&pool, 1, 3);
        let query = d.pick(&[
            "SELECT id FROM limited WHERE v = %s",
            "UPDATE limited SET v = %s WHERE id = 1",
            "INSERT INTO limited (id, v) VALUES (1, %s)",
            "SELECT id FROM limited WHERE v IN (%s, 'zz')",
        ]);
        (column, literals, query)
    };
    check(case, |(column, literals, query)| {
        prop_assume!(column.text || !query.contains("'zz'"));
        let rejected: BTreeSet<String> = {
            let (client, _) = &mut *server
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            client
                .batch_execute(&format!(
                    "DROP TABLE IF EXISTS limited; DROP TYPE IF EXISTS kind; {}",
                    column.schema
                ))
                .expect("creates the table");
            literals
                .iter()
                .filter(|value| {
                    let insert = format!("INSERT INTO limited VALUES (1, {value})");
                    let rejected = client.batch_execute(&insert).is_err();
                    client
                        .batch_execute("DELETE FROM limited")
                        .expect("empties the table");
                    rejected
                })
                .map(|value| decimal(value))
                .collect()
        };
        let schema = engine::schema(&column.schema, "postgres");
        let python: Vec<String> = literals
            .iter()
            .map(|value| value.replace('\'', "\""))
            .collect();
        let source = format!(
            "from typing import Literal\n\nfrom sqlty import SQL\n\nq = SQL[{}, tuple[Literal[{}]]]({})\n",
            if query.starts_with("SELECT") { "tuple[int]" } else { "tuple[()]" },
            python.join(", "),
            python::literal(&format!("--sql\n{query}"))
        );
        let found = engine::check(&source, "postgres", &schema, None);
        let reported: BTreeSet<String> = found
            .iter()
            .filter(|(rule, _)| *rule == "params-type-mismatch")
            .flat_map(|(_, message)| never(message))
            .collect();
        // A `CHAR` pads its values, so sqlty does not judge them: it may only report fewer.
        let judged = !column.schema.contains("CHAR(");
        prop_assert!(
            reported.is_subset(&rejected) && (!judged || reported == rejected),
            "reported {:?}, the server rejects {:?}\n{}\n{}\n{:?}",
            reported,
            rejected,
            column.schema,
            source,
            found
        );
        Ok(())
    });
}
