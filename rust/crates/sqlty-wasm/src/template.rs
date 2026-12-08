use serde::de::IgnoredAny;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlty_python::rules::{Rule, RuleConfig, Severity};

use crate::typescript::Driver;

#[derive(Deserialize)]
pub struct Template {
    quasis: Vec<Quasi>,
    #[serde(default)]
    expressions: Vec<Expression>,
    #[serde(default)]
    type_arguments: Option<TypeArguments>,
    #[serde(default)]
    tag: Span,
    #[serde(default)]
    target: Target,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Quasi {
    Pieces { pieces: Vec<Piece> },
    Piece(Piece),
}

#[derive(Deserialize)]
struct Piece {
    raw: String,
    start: usize,
}

#[derive(Deserialize)]
struct Expression {
    start: usize,
    end: usize,
    #[serde(default)]
    members: Vec<Member>,
}

#[derive(Clone, Copy, Default, Deserialize)]
struct Span {
    start: usize,
    end: usize,
}

#[derive(Deserialize)]
struct TypeArguments {
    start: usize,
    end: usize,
    #[serde(default)]
    inner: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    #[serde(default)]
    transform: Option<String>,
    #[serde(default)]
    field_transform: Option<String>,
    #[serde(default)]
    skip_type_annotations: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Member {
    String(String),
    Number(String),
    Bigint(String),
    Boolean(bool),
    Date(IgnoredAny),
    Null(IgnoredAny),
    Undefined(IgnoredAny),
}

struct Segment {
    at: usize,
    length: usize,
    start: usize,
    units: Option<Vec<usize>>,
    end: usize,
}

pub(crate) struct Composed {
    pub(crate) sql: String,
    segments: Vec<Segment>,
}

pub(crate) fn cook(raw: &[u16]) -> (Vec<u16>, Vec<usize>) {
    let mut text = Vec::new();
    let mut units = Vec::new();
    let mut i = 0;
    while let Some(&unit) = raw.get(i) {
        let (value, length) = if unit == u16::from(b'\\') {
            escape(raw.get(i + 1..).unwrap_or_default())
        } else {
            (vec![unit], 1)
        };
        units.extend(std::iter::repeat_n(i, value.len()));
        text.extend(value);
        i += length;
    }
    units.push(raw.len());
    (text, units)
}

fn escape(rest: &[u16]) -> (Vec<u16>, usize) {
    let hex = |digits: &[u16]| {
        let text = String::from_utf16(digits).ok()?;
        text.chars()
            .all(|c| c.is_ascii_hexdigit())
            .then(|| u32::from_str_radix(&text, 16).ok())?
    };
    let code = |point: u32| {
        let c = char::from_u32(point).unwrap_or(char::REPLACEMENT_CHARACTER);
        c.encode_utf16(&mut [0; 2]).to_vec()
    };
    let unit = |c: u8| u16::from(c);
    let braced = rest
        .strip_prefix(&[unit(b'u'), unit(b'{')])
        .and_then(|tail| {
            let close = tail.iter().position(|&u| u == unit(b'}'))?;
            Some((hex(tail.get(..close)?).filter(|_| close > 0)?, close + 4))
        });
    let fixed = |prefix: u8, digits: usize| {
        let tail = rest.strip_prefix(&[unit(prefix)])?;
        Some((hex(tail.get(..digits)?)?, digits + 2))
    };
    if let Some((point, length)) = braced.or_else(|| fixed(b'u', 4)).or_else(|| fixed(b'x', 2)) {
        return (code(point), length);
    }
    match rest {
        [] => (vec![unit(b'\\')], 1),
        [0x0D, 0x0A, ..] => (Vec::new(), 3),
        [0x0A | 0x0D | 0x2028 | 0x2029, ..] => (Vec::new(), 2),
        [c, ..] => {
            let simple = match *c {
                0x6E => 0x0A,
                0x74 => 0x09,
                0x72 => 0x0D,
                0x62 => 0x08,
                0x66 => 0x0C,
                0x76 => 0x0B,
                0x30 => 0x00,
                other => other,
            };
            (vec![simple], 2)
        }
    }
}

impl Template {
    pub(crate) fn compose(&self, dialect: &str) -> Composed {
        let mut sql = Vec::new();
        let mut segments = Vec::new();
        for (i, quasi) in self.quasis.iter().enumerate() {
            let pieces = match quasi {
                Quasi::Pieces { pieces } => pieces.as_slice(),
                Quasi::Piece(piece) => std::slice::from_ref(piece),
            };
            for piece in pieces {
                let raw: Vec<u16> = piece.raw.encode_utf16().collect();
                let (text, units) = cook(&raw);
                let end = piece.start + units.last().copied().unwrap_or_default();
                segments.push(Segment {
                    at: sql.len(),
                    length: text.len(),
                    start: piece.start,
                    units: Some(units),
                    end,
                });
                sql.extend(text);
            }
            if let Some(expression) = self.expressions.get(i) {
                let placeholder = match dialect {
                    "mysql" => "?".to_string(),
                    _ => format!("${}", i + 1),
                };
                let placeholder: Vec<u16> = placeholder.encode_utf16().collect();
                segments.push(Segment {
                    at: sql.len(),
                    length: placeholder.len(),
                    start: expression.start,
                    units: None,
                    end: expression.end,
                });
                sql.extend(placeholder);
            }
        }
        Composed {
            sql: String::from_utf16_lossy(&sql),
            segments,
        }
    }

    pub(crate) fn check(
        &self,
        dialect: &str,
        driver: Driver,
        rules: &RuleConfig,
        ask: impl Fn(&str, Vec<Vec<Value>>) -> Value,
    ) -> Value {
        let composed = self.compose(dialect);
        let mut answer = ask(&composed.sql, Vec::new());
        if answer.get("error").is_some() {
            return answer;
        }
        let mut found: Vec<Value> = answer["diagnostics"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let severity = rules.severity(Rule::ParamTypeMismatch);
        if severity != Severity::Ignore && self.expressions.iter().any(|e| !e.members.is_empty()) {
            let params = answer["params"].as_array().cloned().unwrap_or_default();
            let mut values = Vec::new();
            for (i, expression) in self.expressions.iter().enumerate() {
                let sql_type = params.get(i).and_then(|param| param["sql_type"].as_str());
                let each: Vec<Sent> = expression
                    .members
                    .iter()
                    .filter_map(|member| sent(member, sql_type, driver))
                    .collect();
                let error = each.iter().find_map(|value| match value {
                    Sent::Error(error) => Some(error),
                    _ => None,
                });
                if let Some(error) = error {
                    found.push(json!({"rule": Rule::ParamTypeMismatch.name(), "message": format!("parameter {} {error}", i + 1), "severity": severity.as_str(), "param": i + 1, "start": 0, "end": 0, "fix": []}));
                    values.push(Vec::new());
                } else {
                    values.push(each.into_iter().map(Sent::value).collect());
                }
            }
            let judged = ask(&composed.sql, values);
            found.extend(
                judged["diagnostics"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|d| d.get("param").is_some())
                    .cloned(),
            );
        }
        let mut problems: Vec<Value> = found.iter().map(|d| self.problem(&composed, d)).collect();
        let returns_rows = answer["returns_rows"] == true;
        if let Some(written) = self.type_arguments.as_ref().filter(|_| !returns_rows) {
            let severity = rules.severity(Rule::RowTypeWithoutRows);
            if severity != Severity::Ignore {
                problems.push(json!({
                    "rule": Rule::RowTypeWithoutRows.name(),
                    "message": "the statement returns no rows: remove the row type",
                    "severity": severity.as_str(),
                    "start": written.start,
                    "end": written.end,
                    "fix": [{"start": written.start, "end": written.end, "replacement": ""}],
                }));
            }
        }
        let columns = answer["columns"].as_array().cloned();
        if let Some(columns) = columns.filter(|_| returns_rows && problems.is_empty()) {
            let typed = self.row_type(&columns, &mut problems);
            answer["type"] = json!(typed);
        }
        answer["sql"] = json!(composed.sql);
        answer["problems"] = json!(problems);
        answer
    }

    fn problem(&self, composed: &Composed, found: &Value) -> Value {
        let at = |key: &str| {
            found[key]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or_default()
        };
        let (start, end) = composed.range(at("start"), at("end"));
        let fix: Vec<Value> = found["fix"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|edit| {
                let at = |key: &str| {
                    edit[key]
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .unwrap_or_default()
                };
                let (start, end) = composed.range(at("start"), at("end"));
                json!({"start": start, "end": end, "replacement": edit["replacement"]})
            })
            .collect();
        let (start, end) = match found["param"].as_u64().and_then(|n| {
            self.expressions
                .get(usize::try_from(n).ok()?.checked_sub(1)?)
        }) {
            Some(expression) => (expression.start, expression.end),
            None => (start, end),
        };
        json!({"rule": found["rule"], "message": found["message"], "severity": found["severity"], "start": start, "end": end, "fix": fix})
    }

    fn row_type(&self, columns: &[Value], problems: &mut Vec<Value>) -> Option<String> {
        let target = &self.target;
        let rename = |name: &str| field(target.field_transform.as_deref(), name);
        let names: Vec<&str> = columns
            .iter()
            .map(|c| c["name"].as_str().unwrap_or_default())
            .collect();
        let keys: Vec<String> = names.iter().map(|name| key(&rename(name))).collect();
        let mut seen = std::collections::HashMap::new();
        let shared =
            names
                .iter()
                .zip(&keys)
                .find_map(|(name, key)| match seen.insert(key, *name) {
                    Some(first) if first != *name => Some((first, *name, key)),
                    _ => None,
                });
        let unique = keys.iter().collect::<std::collections::HashSet<_>>().len() == keys.len();
        let typed = unique.then(|| {
            let members: Vec<String> = keys
                .iter()
                .zip(columns)
                .map(|(key, c)| format!("{key}: {}", c["typescript"].as_str().unwrap_or("unknown")))
                .collect();
            let typed = match members.is_empty() {
                true => "Record<string, never>".to_string(),
                false => format!("{{ {} }}", members.join("; ")),
            };
            match &target.transform {
                Some(transform) => transform.replace("{type}", &typed),
                None => typed,
            }
        });
        if target.skip_type_annotations {
            return typed;
        }
        let Some(typed) = typed else {
            let (first, second, key) = shared?;
            problems.push(json!({
                "rule": "row-type",
                "message": format!("Columns `{first}` and `{second}` both become the key `{key}`: alias one"),
                "severity": "error",
                "missing": false,
                "start": self.tag.start,
                "end": self.tag.end,
                "fix": [],
            }));
            return None;
        };
        let written = self.type_arguments.as_ref();
        if written.is_some_and(|w| {
            w.inner
                .as_deref()
                .is_none_or(|inner| normalized(inner) == normalized(&typed))
        }) {
            return Some(typed);
        }
        let (start, end, message) = match written {
            Some(w) => (
                w.start,
                w.end,
                format!("Row type does not match the query: expected {typed}"),
            ),
            None => (
                self.tag.end,
                self.tag.end,
                format!("Query is missing its row type: {typed}"),
            ),
        };
        problems.push(json!({
            "rule": "row-type",
            "message": message,
            "severity": "error",
            "missing": written.is_none(),
            "start": written.map_or(self.tag.start, |_| start),
            "end": written.map_or(self.tag.end, |_| end),
            "fix": [{"start": start, "end": end, "replacement": format!("<{typed}>")}],
        }));
        Some(typed)
    }
}

impl Composed {
    fn offset(&self, at: usize, is_end: bool) -> usize {
        let inside = |s: &&Segment| match is_end {
            true => s.at < at && at <= s.at + s.length,
            false => s.at <= at && at < s.at + s.length,
        };
        let fallback = match is_end {
            true => self.segments.first(),
            false => self.segments.last(),
        };
        let Some(found) = self.segments.iter().find(inside).or(fallback) else {
            return 0;
        };
        match &found.units {
            None if is_end => found.end,
            None => found.start,
            Some(units) => {
                let index = at.saturating_sub(found.at).min(found.length);
                found.start + units.get(index).copied().unwrap_or_default()
            }
        }
    }

    pub(crate) fn range(&self, start: usize, end: usize) -> (usize, usize) {
        let from = self.offset(start, false);
        (from, self.offset(end, true).max(from + 1))
    }

    pub(crate) fn at(&self, source: usize) -> Option<usize> {
        self.segments.iter().find_map(|s| {
            let units = s.units.as_ref()?;
            (s.start <= source && source <= s.end).then(|| {
                s.at + units
                    .iter()
                    .position(|unit| s.start + unit >= source)
                    .unwrap_or_default()
            })
        })
    }
}

enum Sent {
    Text(String),
    Null,
    Error(String),
}

impl Sent {
    fn value(self) -> Value {
        match self {
            Sent::Text(text) => json!({ "text": text }),
            Sent::Null | Sent::Error(_) => json!({ "null": true }),
        }
    }
}

const AT: &str = "2024-01-02T03:04:05.000Z";

fn sent(member: &Member, sql_type: Option<&str>, driver: Driver) -> Option<Sent> {
    let spelled = sql_type.unwrap_or_default();
    let spelled = match spelled.ends_with(')') {
        true => spelled.split_once('(').map_or(spelled, |(name, _)| name),
        false => spelled,
    };
    let name = spelled.trim();
    let postgres = driver == Driver::Postgres;
    match member {
        Member::Null(_) => return Some(Sent::Null),
        Member::Undefined(_) if driver == Driver::Pg => return Some(Sent::Null),
        _ if !matches!(driver, Driver::Pg | Driver::Postgres) => return None,
        Member::Undefined(_) => {
            return Some(Sent::Error(
                "is undefined, which postgres.js does not send".to_string(),
            ))
        }
        _ => {}
    }
    if postgres && matches!(name, "JSON" | "JSONB") {
        return Some(match member {
            Member::Bigint(value) => Sent::Error(format!(
                "is {value}n, which postgres.js cannot send as JSON"
            )),
            Member::Date(_) => Sent::Text(json!(AT).to_string()),
            Member::String(value) => Sent::Text(json!(value).to_string()),
            Member::Number(value) => Sent::Text(value.clone()),
            Member::Boolean(value) => Sent::Text(value.to_string()),
            Member::Null(_) | Member::Undefined(_) => Sent::Null,
        });
    }
    if postgres && name == "BOOLEAN" {
        return None;
    }
    if let (true, "DATE" | "TIMESTAMP" | "TIMESTAMPTZ", Member::Number(value)) =
        (postgres, name, member)
    {
        let readable = value.parse::<f64>().is_ok_and(|ms| ms.abs() <= 8.64e15);
        return (!readable).then(|| {
            Sent::Error(format!(
                "is {value}, which postgres.js cannot read as a date"
            ))
        });
    }
    Some(Sent::Text(match member {
        Member::Date(_) if driver == Driver::Pg => "2024-01-02T03:04:05.000+00:00".to_string(),
        Member::Date(_) => AT.to_string(),
        Member::String(value) | Member::Number(value) | Member::Bigint(value) => value.clone(),
        Member::Boolean(value) => value.to_string(),
        Member::Null(_) | Member::Undefined(_) => return Some(Sent::Null),
    }))
}

fn key(name: &str) -> String {
    let mut chars = name.chars();
    let identifier = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    match identifier {
        true => name.to_string(),
        false => json!(name).to_string(),
    }
}

fn field(transform: Option<&str>, name: &str) -> String {
    match transform {
        Some("camel") => camel(name),
        Some("pascal") => {
            let camel = camel(name);
            let mut chars = camel.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
        Some("snake") => snake(name),
        Some("screaming snake") => snake(name).to_uppercase(),
        _ => name.to_string(),
    }
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut underscores = String::new();
    for c in name.chars() {
        match c {
            '_' => underscores.push(c),
            'a'..='z' | '0'..='9' if !underscores.is_empty() => {
                underscores.clear();
                out.push(c.to_ascii_uppercase());
            }
            _ => {
                out.push_str(&underscores);
                underscores.clear();
                out.push(c);
            }
        }
    }
    out + &underscores
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    let mut previous = None;
    for c in name.chars() {
        if c.is_ascii_uppercase()
            && previous.is_some_and(|p: char| p.is_ascii_lowercase() || p.is_ascii_digit())
        {
            out.push('_');
        }
        out.push(c);
        previous = Some(c);
    }
    out.to_lowercase()
}

fn normalized(text: &str) -> String {
    let squeezed: Vec<char> = text
        .chars()
        .filter(|&c| !(c.is_whitespace() || c == '\u{FEFF}' || c == ';' || c == ','))
        .collect();
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = squeezed.get(i) {
        let closed = (c == '\'')
            .then(|| {
                squeezed
                    .get(i + 1..)?
                    .iter()
                    .position(|&n| matches!(n, '\'' | '"' | '\\'))
            })
            .flatten()
            .filter(|&n| squeezed.get(i + 1 + n) == Some(&'\''));
        match closed {
            Some(n) => {
                out.push('"');
                out.extend(squeezed.get(i + 1..i + 1 + n).into_iter().flatten());
                out.push('"');
                i += n + 2;
            }
            None => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}
