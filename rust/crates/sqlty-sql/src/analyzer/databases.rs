use std::fmt::Write as _;

use crate::Pattern;

use super::suggest::closest;
use super::SchemaData;

/// The name of the top-level database, which a marker may name like any other.
pub const DEFAULT: &str = "default";

/// The database named on the first line of `sql`, a `--` comment holding `sqlty:` and then
/// `db=NAME`; a line break may be escaped, as in source text.
pub fn database_name(sql: &str) -> Option<&str> {
    static NAME: Pattern = Pattern::new(r"\A\s*--[^\n\\]*?\bsqlty:\s*db=([A-Za-z0-9_-]+)");
    let comment = sql.trim_start().strip_prefix("--")?;
    let line = comment.split(['\n', '\\']).next()?;
    line.contains("sqlty:").then_some(())?;
    Some(NAME.on(sql).captures(sql)?.get(1)?.as_str())
}

/// The dialect and schema `sql` is read against: those of the database its first line
/// names, else `dialect` and `schema`. A schema loaded without
/// [`Databases`](super::Databases) is kept, and so is the empty one of a database without
/// a schema, which [`Catalog::absent`](super::SchemaData::absent) tells and which carries
/// its `version`.
pub fn route<'s>(
    sql: &str,
    dialect: &'s str,
    schema: Option<&'s SchemaData>,
) -> (&'s str, Option<&'s SchemaData>) {
    match schema {
        Some(catalog) => route_named(database_name(sql), dialect, catalog),
        None => (dialect, None),
    }
}

/// [`route`] for a query of the database `name`, `None` for the schema's own.
pub fn route_named<'s>(
    name: Option<&str>,
    dialect: &'s str,
    schema: &'s SchemaData,
) -> (&'s str, Option<&'s SchemaData>) {
    let Some(databases) = schema.databases() else {
        return (dialect, Some(schema));
    };
    let other = name
        .filter(|&name| name != databases.name)
        .and_then(|name| databases.others.iter().find(|(other, ..)| other == name));
    match other {
        Some((_, dialect, schema)) => (dialect, schema.as_deref()),
        None => (dialect, Some(schema)),
    }
}

/// Why the database `sql` names is not one of `schema`'s: the message of
/// `unknown-database`, with the closest name when one is close. Without a schema or
/// [`Databases`](super::Databases), only `default` is known.
pub fn unknown_database(sql: &str, schema: Option<&SchemaData>) -> Option<String> {
    unknown_named(database_name(sql)?, schema)
}

/// [`unknown_database`] for the database `name`.
pub fn unknown_named(name: &str, schema: Option<&SchemaData>) -> Option<String> {
    let databases = schema.and_then(SchemaData::databases);
    let mut known = vec![databases.map_or(DEFAULT, |databases| databases.name.as_str())];
    known.extend(
        databases
            .into_iter()
            .flat_map(|databases| databases.others.iter().map(|(other, ..)| other.as_str())),
    );
    if known.contains(&name) {
        return None;
    }
    let mut message = format!("database `{name}` is not configured");
    if let Some(shown) = closest(name, &known) {
        let _ = write!(message, "; did you mean `{shown}`?");
    }
    Some(message)
}
