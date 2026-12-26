use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{json, Value};
use sqlty_drivers::{all, by_dialect, find, Behaviour, Language};
use sqlty_sql::analyzer::{Column, Nullability, SqlDialect};
use sqlty_sql::json::{JsonShape, JsonValue};

use crate::kind::kind;

pub(crate) const COLUMN: &str = "\u{0}typescript:";

pub(crate) type Driver = &'static sqlty_drivers::Driver;

/// The TypeScript types a JavaScript driver gives the values of a row, and the ones a project
/// sets: a key with a dot is `table.column`, any other a SQL type name. The driver follows the
/// dialect unless set.
#[derive(Clone, Default, Deserialize)]
pub struct TypeScript {
    #[serde(default)]
    driver: Option<String>,
    #[serde(default)]
    types: BTreeMap<String, String>,
    #[serde(skip)]
    counts: bool,
}

pub(crate) fn driver_of(dialect: &str) -> Result<Driver, String> {
    by_dialect(Language::TypeScript, dialect).ok_or_else(|| format!("no driver serves {dialect:?}"))
}

pub(crate) fn drivers() -> Value {
    let found: Vec<Value> = defined()
        .map(|driver| json!({ "name": driver.name, "fragment_tags": driver.templates.fragment_tags }))
        .collect();
    json!({ "drivers": found })
}

fn defined() -> impl Iterator<Item = Driver> {
    all()
        .iter()
        .filter(|driver| driver.language == Language::TypeScript)
}

pub(crate) struct Types<'t> {
    driver: Driver,
    dialect: Option<SqlDialect>,
    types: &'t BTreeMap<String, String>,
    counts: bool,
}

impl TypeScript {
    pub(crate) fn columns(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.types
            .iter()
            .filter(|(key, _)| key.contains('.'))
            .map(|(key, ts)| (key.clone(), format!("{COLUMN}{ts}")))
    }

    pub(crate) fn counting(&self, counts: bool) -> Self {
        TypeScript {
            counts,
            ..self.clone()
        }
    }

    pub(crate) fn for_dialect(&self, dialect: &str) -> Result<Types<'_>, String> {
        let fits = driver_of(dialect)?;
        let driver = match self.driver.as_deref() {
            None => fits,
            Some(name) => named(name)?,
        };
        if !fits.dialects.iter().any(|served| driver.serves(served)) {
            return Err(format!(
                "driver {:?} does not fit dialect {dialect:?}; use {:?}",
                driver.name, fits.name
            ));
        }
        Ok(Types {
            driver,
            dialect: dialect.parse().ok(),
            types: &self.types,
            counts: self.counts,
        })
    }
}

fn named(name: &str) -> Result<Driver, String> {
    find(Language::TypeScript, name).ok_or_else(|| {
        let known: Vec<&str> = defined().map(|driver| driver.name).collect();
        format!("driver {name:?} is not one of: {}", known.join(", "))
    })
}

impl Types<'_> {
    pub(crate) fn driver(&self) -> Driver {
        self.driver
    }

    pub(crate) fn types_rows(&self) -> bool {
        !self.counts && !self.driver.does(Behaviour::SqlOnly, None)
    }

    pub(crate) fn column(&self, column: &Column, sql: Option<&str>) -> String {
        let python = column.python_type.as_deref();
        let json = column
            .json
            .as_ref()
            .filter(|shape| **shape != JsonShape::Any);
        let ts = match (python.and_then(|python| python.strip_prefix(COLUMN)), json) {
            (Some(ts), _) => ts.to_string(),
            (None, Some(shape)) if !sql.is_some_and(|sql| self.types.contains_key(sql)) => {
                json_type(shape)
            }
            _ => self.arriving(column, sql, self.sql(sql, python)),
        };
        match column.nullability {
            Nullability::Nullable => format!("{ts} | null"),
            _ => ts,
        }
    }

    pub(crate) fn unreadable(&self, sql: &str) -> bool {
        let name = unsized_name(sql);
        !self.counts
            && !self.types.contains_key(name)
            && self.driver.unreadable(self.dialect_name(), name)
    }

    fn dialect_name(&self) -> &'static str {
        self.dialect.map_or("postgres", SqlDialect::name)
    }

    fn arriving(&self, column: &Column, sql: Option<&str>, ts: String) -> String {
        let name = unsized_name(sql.unwrap_or_default());
        if !column.computed || self.types.contains_key(name) {
            return ts;
        }
        let keys = [name, kind(self.dialect, name).unwrap_or(name)];
        first(self.driver.computed(self.dialect_name(), &keys)).map_or(ts, String::from)
    }

    pub(crate) fn sql(&self, sql: Option<&str>, python: Option<&str>) -> String {
        let Some(sql) = sql else {
            return "unknown".to_string();
        };
        let name = unsized_name(sql);
        if let Some(ts) = self.types.get(name) {
            return ts.clone();
        }
        if self.unreadable(name) {
            return "unknown".to_string();
        }
        let Some(element) = name
            .strip_prefix("ARRAY<")
            .and_then(|e| e.strip_suffix('>'))
        else {
            return narrowed(self.scalar(name, python).unwrap_or("string"), python);
        };
        let inner = unsized_name(element);
        let item = python.and_then(|p| p.strip_prefix("list[")?.strip_suffix(']'));
        if inner.starts_with("ARRAY<") {
            return format!("{}[]", self.sql(Some(inner), item));
        }
        if let Some(ts) = self.types.get(inner) {
            return format!("{}[]", wrap(ts.clone()));
        }
        match self.array(inner, item) {
            Some(ts) => format!("{}[]", wrap(narrowed(ts, item))),
            None if self.driver.does(Behaviour::UnknownArraysAsText, None) => "string".to_string(),
            None => format!("{}[]", wrap(narrowed("string", item))),
        }
    }

    fn scalar(&self, name: &str, python: Option<&str>) -> Option<&'static str> {
        first(
            self.driver
                .read(self.dialect_name(), name, kind(self.dialect, name)),
        )
        .or_else(|| self.driver.class(stored(python?)))
        .or_else(|| self.driver.otherwise())
    }

    fn array(&self, name: &str, python: Option<&str>) -> Option<&'static str> {
        first(self.driver.array(self.dialect_name(), name)).or_else(|| self.scalar(name, python))
    }
}

fn stored(python: &str) -> &str {
    match python.starts_with("typing.Literal[") {
        true => "str",
        false => python,
    }
}

fn first(types: Option<&'static [&'static str]>) -> Option<&'static str> {
    types?.first().copied()
}

fn unsized_name(sql: &str) -> &str {
    match sql.find('(') {
        Some(at) if sql.ends_with(')') => sql[..at].trim(),
        _ => sql.trim(),
    }
}

fn narrowed(ts: &str, python: Option<&str>) -> String {
    match ts {
        "string" => labels(python),
        _ => None,
    }
    .unwrap_or_else(|| ts.to_string())
}

fn labels(python: Option<&str>) -> Option<String> {
    let mut rest = python?.strip_prefix("typing.Literal[")?.strip_suffix(']')?;
    let mut values = Vec::new();
    while !rest.is_empty() {
        let quoted = rest.trim_start().strip_prefix('\'')?.split_once('\'');
        let (value, after) = quoted.filter(|(value, _)| !value.contains('\\'))?;
        rest = after.trim_start();
        rest = rest.strip_prefix(',').unwrap_or(rest);
        values.push(format!("'{value}'"));
    }
    Some(values.join(" | "))
}

fn json_type(shape: &JsonShape) -> String {
    match shape {
        JsonShape::Any | JsonShape::Never => "unknown".to_string(),
        JsonShape::Null => "null".to_string(),
        JsonShape::Boolean => "boolean".to_string(),
        JsonShape::Integer | JsonShape::Number => "number".to_string(),
        JsonShape::String => "string".to_string(),
        JsonShape::Strings(labels) => {
            let labels: Vec<String> = labels
                .iter()
                .map(|label| {
                    match label.contains(['\\', '\'']) || label.chars().any(char::is_control) {
                        true => serde_json::to_string(label).unwrap_or_default(),
                        false => format!("'{label}'"),
                    }
                })
                .collect();
            labels.join(" | ")
        }
        JsonShape::Integers(labels) => {
            let labels: Vec<String> = labels.iter().map(i64::to_string).collect();
            labels.join(" | ")
        }
        JsonShape::Array(item) => format!("{}[]", wrap(json_value(item))),
        JsonShape::Map(item) => format!("Record<string, {}>", json_value(item)),
        JsonShape::Object(fields) if fields.is_empty() => "Record<string, never>".to_string(),
        JsonShape::Object(fields) => {
            let fields: Vec<String> = fields
                .iter()
                .map(|field| {
                    let optional = if field.optional { "?" } else { "" };
                    format!(
                        "{}{optional}: {}",
                        key(&field.name),
                        json_value(&field.value)
                    )
                })
                .collect();
            format!("{{ {} }}", fields.join("; "))
        }
    }
}

fn json_value(value: &JsonValue) -> String {
    let ts = json_type(&value.shape);
    let bare = matches!(
        value.shape,
        JsonShape::Null | JsonShape::Any | JsonShape::Never
    );
    match value.nullable && !bare {
        true => format!("{ts} | null"),
        false => ts,
    }
}

fn key(name: &str) -> String {
    let mut chars = name.chars();
    let word = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    match word {
        true => name.to_string(),
        false => serde_json::to_string(name).unwrap_or_default(),
    }
}

fn wrap(ts: String) -> String {
    match ts.contains(['|', '&']) {
        true => format!("({ts})"),
        false => ts,
    }
}
