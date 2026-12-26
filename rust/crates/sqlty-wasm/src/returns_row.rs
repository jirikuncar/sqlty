use serde::Deserialize;
use serde_json::{json, Value};
use sqlty_python::rules::Rule;
use sqlty_sql::analyzer::SqlDialect;

use crate::kind::kind;
use crate::typescript::Driver;

#[derive(Deserialize)]
pub(crate) struct Call {
    pub(crate) name: String,
    #[serde(default)]
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    key: String,
    start: usize,
    end: usize,
    #[serde(default)]
    value_start: usize,
    #[serde(default)]
    value_end: usize,
    #[serde(default)]
    value: Value,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Declared {
    Codec(String),
    Column {
        #[serde(rename = "codecId")]
        codec: String,
        #[serde(default)]
        nullable: bool,
    },
}

impl Declared {
    fn parts(&self) -> (&str, bool) {
        match self {
            Declared::Codec(codec) => (codec, false),
            Declared::Column { codec, nullable } => (codec, *nullable),
        }
    }
}

pub(crate) struct Finding {
    pub(crate) rule: Rule,
    pub(crate) message: String,
    pub(crate) span: (usize, usize),
    pub(crate) fix: Value,
}

impl Call {
    pub(crate) fn judge(&self, columns: &[Value], driver: Driver) -> Vec<Finding> {
        if driver.templates.declares != Some(&self.name) || columns.iter().any(|c| c["name"] == "*")
        {
            return Vec::new();
        }
        let judge = |entry: &Entry| {
            let declared = Declared::deserialize(&entry.value).ok()?;
            let column = columns
                .iter()
                .find(|column| column["name"] == entry.key.as_str());
            Some(match column {
                Some(column) => entry.judge(&declared, column, driver),
                None => vec![entry.missing(&self.name)],
            })
        };
        self.entries.iter().filter_map(judge).flatten().collect()
    }
}

impl Entry {
    fn missing(&self, method: &str) -> Finding {
        Finding {
            rule: Rule::ColumnNameMismatch,
            message: format!(
                "`{}` in `{method}` matches no column of the query",
                self.key
            ),
            span: (self.start, self.end),
            fix: json!([]),
        }
    }

    fn judge(&self, declared: &Declared, column: &Value, driver: Driver) -> Vec<Finding> {
        let (codec, declared) = declared.parts();
        let name = &self.key;
        let sql_type = column["sql_type"].as_str().unwrap_or_default();
        let bare = sql_type.split_once('(').map_or(sql_type, |(name, _)| name);
        let kind = kind(Some(SqlDialect::POSTGRES), bare);
        let best = driver.codec(bare, kind);
        let judged = kind.is_some() || best.is_some() || bare.starts_with("ARRAY<");
        let undecoded = judged && driver.decodes(codec, bare, kind) == Some(false);
        let nullable = column["nullable"].as_bool().unwrap_or(declared);
        let mut found = Vec::new();
        if undecoded {
            let instead = best.map_or_else(String::new, |best| format!(": declare `{best}`"));
            found.push((
                Rule::ColumnTypeMismatch,
                format!("column `{name}` is {sql_type}, which `{codec}` does not decode{instead}"),
            ));
        }
        match (nullable, declared) {
            (true, false) => found.push((
                Rule::NullableMismatch,
                format!("column `{name}` can be NULL: declare `nullable: true`"),
            )),
            (false, true) => found.push((
                Rule::RedundantOptional,
                format!("column `{name}` is never NULL: drop `nullable: true`"),
            )),
            _ => {}
        }
        let codec = match undecoded {
            true => best,
            false => Some(codec),
        };
        let mut fix = codec.map(|codec| self.rewritten(codec, nullable));
        found
            .into_iter()
            .map(|(rule, message)| Finding {
                rule,
                message,
                span: (self.start, self.end),
                fix: fix.take().unwrap_or_else(|| json!([])),
            })
            .collect()
    }

    fn rewritten(&self, codec: &str, nullable: bool) -> Value {
        let codec = json!(codec);
        let value = match nullable {
            true => format!("{{ codecId: {codec}, nullable: true }}"),
            false => codec.to_string(),
        };
        json!([{"start": self.value_start, "end": self.value_end, "title": format!("Declare `{value}`"), "replacement": value}])
    }
}
