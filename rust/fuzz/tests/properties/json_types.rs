//! `sqlty_python::json_types`: the `TypedDict`s of JSON columns of known shape are written
//! once: writing them again leaves the module as it is, whatever objects, arrays,
//! aggregates and literals nest in the columns, and wherever the queries are.

use std::sync::LazyLock;

use proptest::prelude::*;
use sqlty_python::options::Options;
use sqlty_sql::analyzer::Schema;

use crate::draw::{check, Draw};
use crate::engine::{self, VERSION};

static SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
    engine::schema(
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, tags JSONB, born DATE NOT NULL);",
        "postgres",
    )
});

const KEYS: &[&str] = &[
    "n", "id", "a b", "class", "é", "Item", "x1", "1x", "", "_", "match",
];
const ALIASES: &[&str] = &["doc", "Doc", "order_lines", "x", "1", "a b", "é", "class"];

fn shape(d: &mut Draw<'_>, depth: usize) -> String {
    let scalars = [
        "1", "1.5", "'a'", "true", "NULL", "name", "id", "tags", "born",
    ];
    let kinds = if depth < 3 { 16 } else { scalars.len() };
    match d.int(0, kinds - 1) {
        i if i < scalars.len() => scalars[i].to_string(),
        9..=11 => {
            let fields: Vec<String> = d
                .subset(KEYS, 0, 3)
                .into_iter()
                .map(|key| format!("'{key}', {}", shape(d, depth + 1)))
                .collect();
            format!("jsonb_build_object({})", fields.join(", "))
        }
        12 => format!("jsonb_build_array({})", shape(d, depth + 1)),
        13 => format!("jsonb_agg({})", shape(d, depth + 1)),
        14 => format!("jsonb_object_agg(name, {})", shape(d, depth + 1)),
        _ => d
            .pick(&["'{}'::jsonb", "'[1]'::jsonb", "'{\"a\": [1.5]}'::jsonb"])
            .to_string(),
    }
}

fn module(d: &mut Draw<'_>) -> String {
    let mut lines = vec![
        "import typing".to_string(),
        "from sqlty import SQL".to_string(),
    ];
    let place = d.pick(&["{}", "def f():\n    return {}", "{}  # é", "é = [{}]"]);
    let bare = d.bool();
    for _ in 0..d.int(1, 3) {
        let columns = d.list(1, 3, |d| (shape(d, 0), d.pick(ALIASES)));
        let select: Vec<String> = columns
            .iter()
            .map(|(json, alias)| format!("{json} AS \\\"{alias}\\\""))
            .collect();
        let row: Vec<&str> = columns
            .iter()
            .map(|_| d.pick(&["typing.Any", "typing.Any", "int"]))
            .collect();
        let call = format!(
            "SQL[tuple[{}]](\"--sql\\nSELECT {} FROM users GROUP BY id\")",
            row.join(", "),
            select.join(", ")
        );
        let statement = if bare { call } else { format!("q = {call}") };
        let at = d.int(0, lines.len());
        lines.insert(at, place.replace("{}", &statement));
    }
    for extra in d.list(0, 2, |d| {
        d.pick(&[
            "Doc = 1",
            "class DocItem: ...",
            "import os",
            "del X",
            "def X(): ...",
        ])
    }) {
        let at = d.int(0, lines.len());
        lines.insert(at, extra.to_string());
    }
    let eol = d.pick(&["\n", "\n", "\r\n"]);
    let text = lines.join(eol).replace('\n', eol).replace("\r\r", "\r");
    text + d.pick(&[eol, ""])
}

#[test]
fn json_types_are_written_once() {
    let options = Options::new("postgres", Some(&SCHEMA), None, false).expect("a known dialect");
    check(module, |source| {
        let write = |text: &str| sqlty_python::json_types::add_json_types(text, &options, VERSION);
        let written = write(&source);
        prop_assert_eq!(write(&written), written.clone(), "{}", written);
        Ok(())
    });
}
