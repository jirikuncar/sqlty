use std::collections::BTreeMap;

use serde::Deserialize;
use sqlty_sql::analyzer::{Column, Nullability};
use sqlty_sql::json::{JsonShape, JsonValue};

const INTERVAL: &str = "import(\"postgres-interval\").IPostgresInterval";
pub(crate) const COLUMN: &str = "\u{0}typescript:";

/// The TypeScript types a JavaScript driver gives the values of a row, and the ones a project
/// sets: a key with a dot is `table.column`, any other a SQL type name.
#[derive(Default, Deserialize)]
pub struct TypeScript {
    #[serde(default)]
    driver: Driver,
    #[serde(default)]
    types: BTreeMap<String, String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Driver {
    Pg,
    #[default]
    Postgres,
}

impl TypeScript {
    pub(crate) fn columns(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.types
            .iter()
            .filter(|(key, _)| key.contains('.'))
            .map(|(key, ts)| (key.clone(), format!("{COLUMN}{ts}")))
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
            _ => self.sql(sql, python),
        };
        match column.nullability {
            Nullability::Nullable => format!("{ts} | null"),
            _ => ts,
        }
    }

    pub(crate) fn sql(&self, sql: Option<&str>, python: Option<&str>) -> String {
        let Some(sql) = sql else {
            return "unknown".to_string();
        };
        let name = unsized_name(sql);
        if let Some(ts) = self.types.get(name) {
            return ts.clone();
        }
        let Some(element) = name
            .strip_prefix("ARRAY<")
            .and_then(|e| e.strip_suffix('>'))
        else {
            return narrowed(self.scalar(name).unwrap_or("string"), python);
        };
        let inner = unsized_name(element);
        let item = python.and_then(|p| p.strip_prefix("list[")?.strip_suffix(']'));
        if inner.starts_with("ARRAY<") {
            return format!("{}[]", self.sql(Some(inner), item));
        }
        if let Some(ts) = self.types.get(inner) {
            return format!("{}[]", wrap(ts.clone()));
        }
        match (&self.driver, self.array(inner)) {
            (_, Some(ts)) => format!("{}[]", wrap(narrowed(ts, item))),
            (Driver::Postgres, None) => format!("{}[]", wrap(narrowed("string", item))),
            (Driver::Pg, None) => "string".to_string(),
        }
    }

    fn scalar(&self, name: &str) -> Option<&'static str> {
        Some(match name {
            "SMALLINT" | "INT" | "INTEGER" | "SERIAL" | "SMALLSERIAL" | "OID" | "REAL"
            | "FLOAT" | "DOUBLE" => "number",
            "BOOLEAN" | "BOOL" => "boolean",
            "DATE" | "TIMESTAMP" | "TIMESTAMPTZ" => "Date",
            "BYTEA" | "VARBINARY" => "Buffer",
            "JSON" | "JSONB" => "unknown",
            "INTERVAL" if matches!(self.driver, Driver::Pg) => INTERVAL,
            _ => return None,
        })
    }

    fn array(&self, name: &str) -> Option<&'static str> {
        if matches!(self.driver, Driver::Postgres) {
            return self.scalar(name);
        }
        Some(match name {
            "NUMERIC" | "DECIMAL" => "number",
            "BIGINT" | "CHAR" | "BPCHAR" | "VARCHAR" | "TEXT" | "MACADDR" | "INET" | "CIDR"
            | "UUID" | "MONEY" | "TIME" | "TIMETZ" | "NUMRANGE" => "string",
            _ => return self.scalar(name),
        })
    }
}

fn unsized_name(sql: &str) -> &str {
    match sql.find('(') {
        Some(at) if sql.ends_with(')') => sql[..at].trim(),
        _ => sql.trim(),
    }
}

fn narrowed(ts: &str, python: Option<&str>) -> String {
    let literal = python.and_then(|p| p.strip_prefix("typing.Literal[")?.strip_suffix(']'));
    let (Some(mut rest), "string") = (literal, ts) else {
        return ts.to_string();
    };
    let mut values = Vec::new();
    while !rest.is_empty() {
        let Some((value, after)) = rest
            .trim_start()
            .strip_prefix('\'')
            .and_then(|text| text.split_once('\''))
            .filter(|(value, _)| !value.contains('\\'))
        else {
            return ts.to_string();
        };
        let after = after.trim_start();
        rest = match after.strip_prefix(',') {
            Some(after) => after,
            None if after.is_empty() => after,
            None => return ts.to_string(),
        };
        values.push(format!("'{value}'"));
    }
    values.join(" | ")
}

fn json_type(shape: &JsonShape) -> String {
    match shape {
        JsonShape::Any | JsonShape::Never => "unknown".to_string(),
        JsonShape::Null => "null".to_string(),
        JsonShape::Boolean => "boolean".to_string(),
        JsonShape::Integer | JsonShape::Number => "number".to_string(),
        JsonShape::String => "string".to_string(),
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
