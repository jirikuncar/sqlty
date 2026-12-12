use std::collections::BTreeMap;

use serde::Deserialize;
use sqlty_sql::analyzer::{Column, Nullability, SqlDialect};
use sqlty_sql::json::{JsonShape, JsonValue};

use crate::kind::{kind, Kind};

const INTERVAL: &str = "import(\"postgres-interval\").IPostgresInterval";
pub(crate) const COLUMN: &str = "\u{0}typescript:";

/// The TypeScript types a JavaScript driver gives the values of a row, and the ones a project
/// sets: a key with a dot is `table.column`, any other a SQL type name. The driver follows the
/// dialect unless set.
#[derive(Clone, Default, Deserialize)]
pub struct TypeScript {
    #[serde(default)]
    driver: Option<Driver>,
    #[serde(default)]
    types: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Driver {
    Pg,
    Postgres,
    Mysql2,
    BetterSqlite3,
}

impl Driver {
    pub(crate) fn of(dialect: &str) -> Self {
        match dialect.parse() {
            Ok(SqlDialect::MySql(_)) => Self::Mysql2,
            Ok(SqlDialect::Sqlite) => Self::BetterSqlite3,
            _ => Self::Postgres,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Pg => "pg",
            Self::Postgres => "postgres",
            Self::Mysql2 => "mysql2",
            Self::BetterSqlite3 => "better-sqlite3",
        }
    }

    fn dialect(self) -> SqlDialect {
        match self {
            Self::Mysql2 => SqlDialect::MYSQL,
            Self::BetterSqlite3 => SqlDialect::Sqlite,
            Self::Pg | Self::Postgres => SqlDialect::POSTGRES,
        }
    }

    fn family(self) -> Self {
        match self {
            Self::Pg => Self::Postgres,
            other => other,
        }
    }
}

pub(crate) struct Types<'t> {
    driver: Driver,
    types: &'t BTreeMap<String, String>,
}

impl TypeScript {
    pub(crate) fn columns(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.types
            .iter()
            .filter(|(key, _)| key.contains('.'))
            .map(|(key, ts)| (key.clone(), format!("{COLUMN}{ts}")))
    }

    pub(crate) fn for_dialect(&self, dialect: &str) -> Result<Types<'_>, String> {
        let fits = Driver::of(dialect);
        let driver = self.driver.unwrap_or(fits);
        if driver.family() != fits {
            return Err(format!(
                "driver {:?} does not fit dialect {dialect:?}; use {:?}",
                driver.name(),
                fits.name()
            ));
        }
        Ok(Types {
            driver,
            types: &self.types,
        })
    }
}

impl Types<'_> {
    pub(crate) fn driver(&self) -> Driver {
        self.driver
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
        match (self.driver, self.array(inner, item)) {
            (_, Some(ts)) => format!("{}[]", wrap(narrowed(ts, item))),
            (Driver::Pg, None) => "string".to_string(),
            (_, None) => format!("{}[]", wrap(narrowed("string", item))),
        }
    }

    fn scalar(&self, name: &str, python: Option<&str>) -> Option<&'static str> {
        let kind = kind(Some(self.driver.dialect()), name);
        match self.driver {
            Driver::Pg | Driver::Postgres => self.postgres(kind?),
            Driver::Mysql2 => mysql2(kind?),
            Driver::BetterSqlite3 => Some(better_sqlite3(kind, python)),
        }
    }

    fn postgres(&self, kind: Kind) -> Option<&'static str> {
        Some(match kind {
            Kind::Int { bits: ..=32, .. } | Kind::Oid | Kind::Float { .. } => "number",
            Kind::Bool => "boolean",
            Kind::Date | Kind::Timestamp => "Date",
            Kind::Bytes => "Buffer",
            Kind::Json => "unknown",
            Kind::Interval if self.driver == Driver::Pg => INTERVAL,
            _ => return None,
        })
    }

    fn array(&self, name: &str, python: Option<&str>) -> Option<&'static str> {
        if self.driver != Driver::Pg {
            return self.scalar(name, python);
        }
        Some(match name {
            "NUMERIC" | "DECIMAL" => "number",
            "BIGINT" | "CHAR" | "BPCHAR" | "VARCHAR" | "TEXT" | "MACADDR" | "INET" | "CIDR"
            | "UUID" | "MONEY" | "TIME" | "TIMETZ" | "NUMRANGE" => "string",
            _ => return self.scalar(name, python),
        })
    }
}

fn mysql2(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::Int { .. } | Kind::Bool | Kind::Float { .. } => "number",
        Kind::Date | Kind::Timestamp => "Date",
        Kind::Bytes => "Buffer",
        Kind::Json | Kind::Geometry => "unknown",
        _ => return None,
    })
}

fn better_sqlite3(kind: Option<Kind>, python: Option<&str>) -> &'static str {
    match python {
        _ if kind == Some(Kind::Json) => "string",
        _ if kind == Some(Kind::Bytes) => "Buffer",
        Some("int" | "float") => "number",
        Some("bytes") => "Buffer",
        Some(python) if python == "str" || python.starts_with("typing.Literal[") => "string",
        _ => "unknown",
    }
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
