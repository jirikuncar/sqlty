use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Deserialize;

use super::signature::{is_upper, Repeat, Signature};
use super::{inherits, is_parameter_type, operand, operand_types, Extension, Types, DIALECTS};

pub(super) const SUFFIX: &str = ".rows.toml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowsFile {
    reference: String,
    dialects: Vec<String>,
    signatures: Vec<String>,
}

struct Rows {
    names: Vec<String>,
    dialects: Vec<&'static str>,
    argument: Types,
    set: bool,
    shape: String,
}

pub(super) fn compile(
    files: &[&(String, String)],
    extensions: &[Extension],
) -> Result<String, String> {
    let mut rows: Vec<Rows> = Vec::new();
    for (file, text) in files {
        let named = |message: String| format!("{file}: {message}");
        let parsed: RowsFile = toml::from_str(text).map_err(|e| named(e.to_string()))?;
        if parsed.reference.trim().is_empty() {
            return Err(named("`reference` must not be empty".to_string()));
        }
        let dialects = dialects(&parsed.dialects).map_err(named)?;
        for text in &parsed.signatures {
            let new = Rows::parse(text, &dialects).map_err(named)?;
            if let Some(name) = rows.iter().find_map(|earlier| earlier.hides(&new)) {
                return Err(named(format!(
                    "an earlier signature of {name} hides {text:?}"
                )));
            }
            rows.push(new);
        }
    }
    Ok(generate(&rows, extensions))
}

fn dialects(names: &[String]) -> Result<Vec<&'static str>, String> {
    let path = |name: &String| {
        { DIALECTS.iter().find(|(known, _)| known == name) }
            .map(|(_, path)| *path)
            .ok_or_else(|| format!("unknown dialect {name:?}"))
    };
    match names {
        [] => Err("`dialects` is empty".to_string()),
        names => names.iter().map(path).collect(),
    }
}

impl Rows {
    fn parse(text: &str, dialects: &[&'static str]) -> Result<Self, String> {
        let signature = Signature::parse(text)?;
        let fail = |message: &str| Err(format!("signature {text:?}: {message}"));
        let argument = match signature.slots.as_slice() {
            [last] if last.repeat == Repeat::Rest => &[][..],
            [first, last] if last.repeat == Repeat::Rest => first.types.as_slice(),
            _ => return fail("takes `(_...)` or `(types, _...)`"),
        };
        if !signature.is_function() {
            return fail("names an upper-case function");
        }
        let (set, row) = match signature.result.strip_prefix("SETOF ") {
            Some(row) => (true, row),
            None => (false, signature.result.as_str()),
        };
        let shape = match row
            .strip_prefix("ROW(")
            .and_then(|row| row.strip_suffix(')'))
        {
            Some(columns) => {
                let columns: Result<Vec<_>, _> = columns.split(", ").map(column).collect();
                format!("RowShape::Columns(&[{}])", columns?.join(", "))
            }
            None if set && row == "@scalar" => "RowShape::Scalar { nullable: false }".to_string(),
            None if set && row == "@scalar?" => "RowShape::Scalar { nullable: true }".to_string(),
            None => return fail("returns `[SETOF ]ROW(name TYPE[?], ...)` or `SETOF @scalar[?]`"),
        };
        Ok(Self {
            names: signature.names,
            dialects: dialects.to_vec(),
            argument: operand_types(argument)?,
            set,
            shape,
        })
    }

    fn hides<'n>(&self, later: &'n Self) -> Option<&'n String> {
        let shared = self
            .dialects
            .iter()
            .any(|name| later.dialects.contains(name));
        let hides = shared && (self.argument.is_none() || self.argument == later.argument);
        { later.names.iter() }.find(|name| hides && self.names.contains(name))
    }
}

fn column(text: &str) -> Result<String, String> {
    let fail = || format!("column {text:?} is not `name TYPE` or `name TYPE?`");
    let (name, sql) = text.split_once(' ').ok_or_else(fail)?;
    let (sql, nullable) = match sql.strip_suffix('?') {
        Some(sql) => (sql, true),
        None => (sql, false),
    };
    let sql = match sql {
        "@unknown" => None,
        sql if is_parameter_type(sql) => Some(sql),
        _ => return Err(format!("unknown column type {sql:?}")),
    };
    match is_upper(&name.to_ascii_uppercase()) {
        true => Ok(format!(
            "RowColumn {{ name: {name:?}, sql: {sql:?}, nullable: {nullable} }}"
        )),
        false => Err(fail()),
    }
}

fn generate(rows: &[Rows], extensions: &[Extension]) -> String {
    let mut by_name: BTreeMap<&str, Vec<&Rows>> = BTreeMap::new();
    for rows in rows {
        for name in &rows.names {
            by_name.entry(name).or_default().push(rows);
        }
    }
    let mut out = String::from("\npub(crate) static ROWS: &[(&str, &[RowsRule])] = &[\n");
    for (name, rules) in by_name {
        let names = |dialect: &str| rules.iter().any(|rows| rows.dialects.contains(&dialect));
        let _ = writeln!(out, "    ({name:?}, &[");
        for rows in &rules {
            let inherited = { extensions.iter() }
                .filter(|(dialect, extends)| {
                    !names(dialect) && inherits(extends, names, &rows.dialects)
                })
                .map(|(dialect, _)| dialect.as_str());
            let dialects: Vec<&str> = rows.dialects.iter().copied().chain(inherited).collect();
            let _ = writeln!(
                out,
                "        RowsRule {{ dialects: &[{}], argument: {}, set: {}, shape: {} }},",
                dialects.join(", "),
                operand(&rows.argument),
                rows.set,
                rows.shape,
            );
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\n");
    out
}
