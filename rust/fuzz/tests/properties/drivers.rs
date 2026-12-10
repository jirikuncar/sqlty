use std::sync::LazyLock;

use proptest::prelude::*;
use sqlty_sql::analyzer::Schema;

use crate::draw::{check, Draw};
use crate::skip;
use crate::{engine, python};

const SCHEMA: &str =
    "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER);";

struct Driver {
    name: &'static str,
    dialect: &'static str,
    convert: &'static str,
}

const DRIVERS: [Driver; 2] = [
    Driver {
        name: "psycopg",
        dialect: "postgres",
        convert: "import os, psycopg\n\
            def convert(query, args):\n    with psycopg.connect(os.environ['SQLTY_PG_DSN']) as conn:\n        psycopg.ClientCursor(conn).mogrify(query, args)\n",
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

const TERMS: [&str; 7] = [
    "id = %s",
    "age = %s",
    "name = %(n)s",
    "age = %(a)s",
    "id = %(n)s",
    "name LIKE 'a%%'",
    "id = 2",
];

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
        return skip::missing(
            "calls_fail_where_the_driver_fails",
            "SQLTY_FUZZ_PYTHON to a Python with psycopg and rustmy",
        );
    }
    let server = std::env::var_os("SQLTY_PG_DSN").is_some();
    match server {
        true => {
            python::run("import os, psycopg\npsycopg.connect(os.environ['SQLTY_PG_DSN']).close()")
                .expect("connects to SQLTY_PG_DSN")
        }
        false => skip::missing(
            "calls_fail_where_the_driver_fails",
            "SQLTY_PG_DSN to check psycopg calls",
        ),
    }
    check(case, |(at, sql, args)| {
        let driver = &DRIVERS[at];
        if driver.name == "psycopg" && !server {
            return Ok(());
        }
        let literal = python::literal(&sql);
        let converted = python::run(&format!("{}convert({literal}, {args})\n", driver.convert));
        let source = format!(
            "import {0}\n\n\ndef run(cur: {0}.Cursor) -> None:\n    cur.execute({literal}, {args})\n",
            driver.name
        );
        let found = engine::check(&source, driver.dialect, &SCHEMAS[at], None);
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
