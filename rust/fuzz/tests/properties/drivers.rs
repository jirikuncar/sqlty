//! psycopg and rustmy calls: sqlty reports a parameter mismatch exactly where the driver's
//! own conversion of the query and its arguments fails, with `SQLTY_FUZZ_PYTHON` having both.

use std::sync::LazyLock;

use proptest::prelude::*;
use sqlty_sql::analyzer::Schema;

use crate::draw::{check, Draw};
use crate::{engine, python};

const SCHEMA: &str =
    "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER);";

/// A driver: its module, dialect and how it converts a query with its arguments, failing
/// where the call would.
struct Driver {
    name: &'static str,
    dialect: &'static str,
    convert: &'static str,
}

const DRIVERS: [Driver; 2] = [
    Driver {
        name: "psycopg",
        dialect: "postgres",
        // Without arguments psycopg sends the query as it is, `%s` included.
        // psycopg's own conversion, from a private module: pinned by uv.lock.
        convert: "import re\nfrom psycopg._queries import PostgresQuery\nfrom psycopg.adapt import Transformer\n\
            def convert(query, args):\n    if not args and re.search('%[s(]', query.replace('%%', '')):\n        raise ValueError(query)\n    PostgresQuery(Transformer()).convert(query, args)\n",
    },
    Driver {
        name: "rustmy",
        dialect: "mysql",
        convert: "from rustmy.converters import interpolate\n\
            def convert(query, args):\n    interpolate(query, args, no_backslash_escapes=False)\n",
    },
];

static SCHEMAS: LazyLock<[Schema; 2]> =
    LazyLock::new(|| DRIVERS.map(|driver| engine::schema(SCHEMA, driver.dialect)));

/// Conditions with a placeholder of either kind, and `%%`.
const TERMS: [&str; 7] = [
    "id = %s",
    "age = %s",
    "name = %(n)s",
    "age = %(a)s",
    "id = %(n)s",
    "name LIKE 'a%%'",
    "id = 2",
];

/// The arguments of `execute`: a tuple, a list, a mapping or a single value.
fn arguments(d: &mut Draw<'_>) -> String {
    let values = ["1", "'x'", "None"];
    match d.int(0, 3) {
        0 => {
            let items = d.list(0, 3, |d| d.pick(&values));
            let comma = if items.len() == 1 { "," } else { "" };
            format!("({}{comma})", items.join(", "))
        }
        1 => format!("[{}]", d.list(0, 3, |d| d.pick(&values)).join(", ")),
        2 => {
            let keys = d.subset(&["n", "a", "x"], 0, 3);
            let items: Vec<String> = keys.iter().map(|k| format!("'{k}': 1")).collect();
            format!("{{{}}}", items.join(", "))
        }
        _ => d.pick(&["1", "'x'"]).to_string(),
    }
}

fn case(d: &mut Draw<'_>) -> (usize, String, String) {
    let terms = d.list(1, 4, |d| d.pick(&TERMS));
    let sql = format!("SELECT id FROM users WHERE {}", terms.join(" OR "));
    (d.int(0, DRIVERS.len() - 1), sql, arguments(d))
}

#[test]
fn calls_fail_where_the_driver_fails() {
    if python::run("import psycopg, rustmy").is_err() {
        return eprintln!(
            "calls_fail_where_the_driver_fails: set SQLTY_FUZZ_PYTHON to a Python with psycopg and rustmy"
        );
    }
    check(case, |(at, sql, args)| {
        let driver = &DRIVERS[at];
        let literal = python::literal(&sql);
        let converted = python::run(&format!("{}convert({literal}, {args})\n", driver.convert));
        let source = format!(
            "import {0}\n\n\ndef run(cur: {0}.Cursor) -> None:\n    cur.execute({literal}, {args})\n",
            driver.name
        );
        let found = engine::check(&source, driver.dialect, &SCHEMAS[at], None);
        // A value of the wrong type is not a binding error.
        let mismatch = found.iter().any(|(rule, message)| {
            *rule == "param-count-mismatch"
                || (*rule == "param-type-mismatch" && !message.starts_with("parameter "))
        });
        prop_assert_eq!(
            mismatch,
            converted.is_err(),
            "{}\n{}: {:?}\nsqlty: {:?}",
            source,
            driver.name,
            converted,
            found
        );
        Ok(())
    });
}
