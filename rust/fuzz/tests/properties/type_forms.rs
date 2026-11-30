//! The Python types sqlty gives SQL types are well formed however deeply arrays, structs,
//! unions and maps nest them: standard library classes, no empty `tuple[]`, and unions of
//! two or more distinct members, none a union itself.

use std::sync::LazyLock;

use proptest::prelude::*;
use sqlty_sql::analyzer::Schema;

use crate::draw::{check, Draw};
use crate::engine;

const STDLIB: &[&str] = &[
    "int",
    "float",
    "str",
    "bytes",
    "bool",
    "decimal.Decimal",
    "datetime.date",
    "datetime.time",
    "datetime.datetime",
    "datetime.timedelta",
    "uuid.UUID",
    "ipaddress.IPv4Address",
    "ipaddress.IPv6Address",
    "ipaddress.IPv4Interface",
    "ipaddress.IPv6Interface",
    "ipaddress.IPv4Network",
    "ipaddress.IPv6Network",
    "typing.Any",
];
const SCALARS: &[&str] = &[
    "SMALLINT",
    "INTEGER",
    "BIGINT",
    "REAL",
    "DOUBLE",
    "DOUBLE PRECISION",
    "DECIMAL(10, 2)",
    "TEXT",
    "VARCHAR",
    "BOOLEAN",
    "BYTEA",
    "BLOB",
    "DATE",
    "TIME",
    "TIMESTAMP",
    "TIMESTAMPTZ",
    "INTERVAL",
    "UUID",
    "JSON",
    "JSONB",
    "INET",
    "CIDR",
    "RECORD",
];
const DIALECTS: [&str; 2] = ["postgres", "duckdb"];

/// Per dialect, its schema and the scalars it types.
static TYPED: LazyLock<[(Schema, Vec<&str>); 2]> = LazyLock::new(|| {
    DIALECTS.map(|dialect| {
        let schema = engine::schema("CREATE TABLE t (c TEXT NOT NULL)", dialect);
        let scalars = SCALARS
            .iter()
            .copied()
            .filter(|spelling| python(spelling, dialect, &schema).is_some())
            .collect();
        (schema, scalars)
    })
});

fn python(spelling: &str, dialect: &str, schema: &Schema) -> Option<String> {
    let query = format!("SELECT CAST(c AS {spelling}) AS c FROM t");
    let column = engine::analyze_select(&query, dialect, Some(schema))?
        .into_iter()
        .next()?;
    let shown = column.display_type()?;
    Some(shown.strip_suffix(" | None").unwrap_or(&shown).to_string())
}

fn spelling(d: &mut Draw<'_>, dialect: usize, leaves: &mut usize) -> String {
    if *leaves <= 1 || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return d.pick(&TYPED[dialect].1).to_string();
    }
    let inner = spelling(d, dialect, leaves);
    if dialect == 0 {
        return inner + d.pick(&["[]", "[3]"]);
    }
    let fields = |d: &mut Draw<'_>, leaves: &mut usize, first: String| {
        let mut types = vec![first];
        types.extend(d.list(0, 2, |d| spelling(d, dialect, leaves)));
        let fields: Vec<_> = types
            .iter()
            .enumerate()
            .map(|(i, t)| format!("f{i} {t}"))
            .collect();
        fields.join(", ")
    };
    match d.int(0, 4) {
        0 => format!("{inner}[]"),
        1 => format!("{inner}[3]"),
        2 => format!("STRUCT({})", fields(d, leaves, inner)),
        3 => format!("UNION({})", fields(d, leaves, inner)),
        _ => format!("MAP({}, {inner})", d.pick(&TYPED[dialect].1)),
    }
}

/// `text` split at `separator` outside brackets.
fn split(text: &str, separator: char) -> Vec<&str> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0, 0);
    for (i, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            c if c == separator && depth == 0 => {
                parts.push(text[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts
}

fn well_formed(python_type: &str) -> bool {
    let members = split(python_type, '|');
    if members.len() > 1 {
        let distinct: std::collections::HashSet<_> = members.iter().collect();
        return distinct.len() == members.len() && members.iter().all(|m| well_formed(m));
    }
    if python_type == "list" || STDLIB.contains(&python_type) {
        return true;
    }
    let Some((head, rest)) = python_type.split_once('[') else {
        return false;
    };
    let Some(rest) = rest.strip_suffix(']') else {
        return false;
    };
    match (head, split(rest, ',').as_slice()) {
        ("list", [item]) | ("tuple", [item, "..."]) => well_formed(item),
        ("tuple", args) if !args.is_empty() => args.iter().all(|arg| well_formed(arg)),
        ("dict", [key, value]) => well_formed(key) && well_formed(value),
        _ => false,
    }
}

#[test]
fn nested_types_are_well_formed() {
    let case = |d: &mut Draw<'_>| {
        let dialect = d.int(0, 1);
        (DIALECTS[dialect], spelling(d, dialect, &mut 6))
    };
    check(case, |(dialect, spelling)| {
        let schema = &TYPED[usize::from(dialect == "duckdb")].0;
        if let Some(python_type) = python(&spelling, dialect, schema) {
            prop_assert!(
                well_formed(&python_type),
                "{dialect}: {spelling} is {python_type}"
            );
        }
        Ok(())
    });
}
