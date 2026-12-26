use serde::de::IgnoredAny;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlty_python::rules::{Rule, RuleConfig, Severity};

use sqlty_drivers::Behaviour;
use sqlty_sql::analyzer::placeholders_after_in;
use sqlty_sql::Dialect;

use crate::returns_row::Call;
use crate::typescript::Driver;

#[derive(Deserialize)]
pub struct Template {
    #[serde(flatten)]
    variants: Variants,
    #[serde(default)]
    type_arguments: Option<TypeArguments>,
    #[serde(default)]
    tag: Tag,
    #[serde(default)]
    call: Option<Call>,
    #[serde(default)]
    target: Target,
    #[serde(default)]
    enforce: Enforce,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Variants {
    Many { variants: Vec<Variant> },
    One(Variant),
}

#[derive(Deserialize)]
struct Variant {
    quasis: Vec<Quasi>,
    #[serde(default)]
    expressions: Vec<Expression>,
}

#[derive(Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Enforce {
    #[default]
    Fix,
    Suggest,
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
    #[serde(default)]
    list: bool,
    #[serde(default)]
    types: Vec<String>,
    #[serde(default)]
    names: Vec<String>,
}

#[derive(Default, Deserialize)]
struct Tag {
    start: usize,
    end: usize,
    #[serde(default)]
    name: Option<String>,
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
    placeholders: Vec<usize>,
    before: Vec<Before>,
    mysql: bool,
}

type Tokens = &'static [(&'static str, &'static str)];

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
    if let Some((unit, length)) = fixed(b'u', 4) {
        return (vec![u16::try_from(unit).unwrap_or(0xFFFD)], length);
    }
    if let Some((point, length)) = braced.or_else(|| fixed(b'x', 2)) {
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

impl Variants {
    fn all(&self) -> &[Variant] {
        match self {
            Variants::Many { variants } => variants,
            Variants::One(variant) => std::slice::from_ref(variant),
        }
    }
}

impl Expression {
    fn token(&self, tokens: Tokens) -> Option<&'static str> {
        tokens
            .iter()
            .find(|(name, _)| self.types.iter().any(|ty| ty == name))
            .map(|(_, sql)| *sql)
    }

    fn unknown_sql(&self, driver: Driver, tag: &Tag) -> bool {
        let templates = &driver.templates;
        let object = |name: &str| Some(name.rsplit_once('.')?.0.to_string());
        let target = tag.name.as_deref();
        let helper = |name: &String| {
            let own = object(name);
            target == Some(name.as_str())
                || own.is_some()
                    && templates.helpers.iter().any(|helper| match *helper {
                        "{tag}" => own == target.and_then(object),
                        helper => own.as_deref() == Some(helper),
                    })
        };
        let fragment = |ty: &String| {
            let ty = ty.as_str();
            templates.fragments.contains(&ty)
                || !templates.interpolates.is_empty() && !templates.interpolates.contains(&ty)
        };
        !self.list
            && match self.types.is_empty() {
                true => self.names.iter().any(helper),
                false => self.types.iter().any(fragment),
            }
    }
}

impl Variant {
    fn compose(&self, dialect: &str, tokens: Tokens) -> Composed {
        let plain = self.render(dialect, tokens, Vec::new());
        if !self
            .expressions
            .iter()
            .any(|e| e.list || !e.types.is_empty())
        {
            return plain;
        }
        let found = placeholders_after_in(&plain.sql, Dialect::POSTGRES);
        let mut found = found.into_iter().peekable();
        let before = plain.placeholders.iter().map(|&at| {
            while found.next_if(|&(start, _)| start < at).is_some() {}
            match found.next_if(|&(start, _)| start == at) {
                Some((_, true)) => Before::NotIn,
                Some((_, false)) => Before::In,
                None => Before::Other,
            }
        });
        self.render(dialect, tokens, before.collect())
    }

    fn render(&self, dialect: &str, tokens: Tokens, before: Vec<Before>) -> Composed {
        let mysql = matches!(dialect.parse(), Ok(Dialect::MySql(_)));
        let mut sql = Vec::new();
        let mut segments = Vec::new();
        let mut placeholders = Vec::new();
        let mut bytes = 0;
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
                bytes += String::from_utf16_lossy(&text).len();
                sql.extend(text);
            }
            if let Some(expression) = self.expressions.get(i) {
                let placeholder = match mysql {
                    true => "?".to_string(),
                    false => format!("${}", i + 1),
                };
                let placeholder = match expression.token(tokens) {
                    Some(sql) => sql.replace("{}", &placeholder),
                    None => placeholder,
                };
                let listed = before.get(i).is_some_and(|found| *found != Before::Other);
                let placeholder = match expression.list && listed {
                    true => format!("({placeholder})"),
                    false => placeholder,
                };
                placeholders.push(bytes);
                bytes += placeholder.len();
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
            placeholders,
            before,
            mysql,
        }
    }

    fn checkable(&self, composed: &Composed, driver: Driver, tag: &Tag) -> bool {
        let known = |expression: &Expression| !expression.unknown_sql(driver, tag);
        self.expressions.iter().all(known)
            && self
                .expressions
                .iter()
                .zip(&composed.before)
                .all(|(expression, found)| {
                    !expression.list
                        || *found != Before::Other && driver.does(Behaviour::ListHelper, None)
                })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    Other,
    In,
    NotIn,
}

impl Template {
    pub(crate) fn compose(&self, dialect: &str) -> Composed {
        self.variants.all().first().map_or_else(
            || Composed {
                sql: String::new(),
                segments: Vec::new(),
                placeholders: Vec::new(),
                before: Vec::new(),
                mysql: false,
            },
            |variant| variant.compose(dialect, &[]),
        )
    }

    pub(crate) fn settle(&mut self, driver: Driver) -> bool {
        let method = self.tag.name.as_deref().unwrap_or_default().rsplit('.');
        let counts = method
            .take(1)
            .any(|method| driver.templates.counts.contains(&method));
        self.target.skip_type_annotations |= counts;
        let own = driver.templates.transform;
        let transform = self.target.transform.take();
        self.target.transform = transform.or(own.map(String::from));
        if let Some(written) = &mut self.type_arguments {
            let list = own == Some("{type}[]") && self.target.transform.as_deref() == own;
            let inner = written.inner.as_deref().filter(|_| list).and_then(listed);
            written.inner = inner.or(written.inner.take());
        }
        counts
    }

    pub(crate) fn check(
        &self,
        dialect: &str,
        driver: Driver,
        rules: &RuleConfig,
        ask: impl Fn(&str, Vec<Vec<Value>>) -> Value,
        arms: impl Fn(&str) -> Vec<Vec<String>>,
    ) -> Value {
        let variants = self.variants.all();
        let composed: Vec<Composed> = variants
            .iter()
            .map(|variant| variant.compose(dialect, driver.templates.tokens))
            .collect();
        let expression = self
            .call
            .as_ref()
            .is_some_and(|call| driver.templates.expressions.contains(&call.name.as_str()));
        if expression
            || variants
                .iter()
                .zip(&composed)
                .any(|(variant, composed)| !variant.checkable(composed, driver, &self.tag))
        {
            return json!({ "problems": [] });
        }
        let mut checked = Vec::new();
        for (variant, composed) in variants.iter().zip(&composed) {
            checked.push(self.check_variant(variant, composed, driver, rules, (&ask, &arms)));
        }
        let agreed = checked
            .windows(2)
            .all(|pair| pair[0].0.get("type") == pair[1].0.get("type"));
        let mut seen = std::collections::HashSet::new();
        let mut problems = Vec::new();
        for (answer, row) in &checked {
            let row = row.iter().filter(|_| agreed);
            for problem in answer["problems"]
                .as_array()
                .into_iter()
                .flatten()
                .chain(row)
            {
                let id = (
                    problem["rule"].to_string(),
                    problem["start"].to_string(),
                    problem["end"].to_string(),
                    problem["message"].to_string(),
                );
                if seen.insert(id) {
                    problems.push(problem.clone());
                }
            }
        }
        let Some((mut answer, _)) = checked.into_iter().next() else {
            return json!({ "problems": [] });
        };
        if !agreed {
            answer.as_object_mut().map(|found| found.remove("type"));
        }
        answer["problems"] = json!(problems);
        answer
    }

    fn check_variant(
        &self,
        variant: &Variant,
        composed: &Composed,
        driver: Driver,
        rules: &RuleConfig,
        (ask, arms): (
            impl Fn(&str, Vec<Vec<Value>>) -> Value,
            impl Fn(&str) -> Vec<Vec<String>>,
        ),
    ) -> (Value, Vec<Value>) {
        let mut answer = ask(&composed.sql, Vec::new());
        let mut found: Vec<Value> = answer["diagnostics"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let severity = rules.severity(Rule::ParamTypeMismatch);
        if severity != Severity::Ignore && variant.expressions.iter().any(|e| !e.members.is_empty())
        {
            let params = answer["params"].as_array().cloned().unwrap_or_default();
            let mut values = Vec::new();
            for (i, expression) in variant.expressions.iter().enumerate() {
                let sql_type = params.get(i).and_then(|param| param["sql_type"].as_str());
                let each: Vec<Sent> = expression
                    .members
                    .iter()
                    .filter_map(|member| sent(member, sql_type, driver, composed))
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
        let mut problems: Vec<Value> = found
            .iter()
            .map(|d| problem(variant, composed, d))
            .collect();
        problems.extend(self.values_after_in(variant, composed, driver, rules));
        let mut row = Vec::new();
        let returns_rows = answer["returns_rows"] == true;
        if let Some(written) = self.type_arguments.as_ref().filter(|_| !returns_rows) {
            let fix = json!([{"start": written.start, "end": written.end, "replacement": "", "title": "Remove the row type"}]);
            problems.extend(self.annotation(
                rules,
                Rule::RowTypeWithoutRows,
                "the statement returns no rows: remove the row type",
                (written.start, written.end),
                &fix,
            ));
        }
        let columns = answer["columns"].as_array().cloned();
        if let (Some(call), Some(columns), true) = (&self.call, &columns, problems.is_empty()) {
            problems.extend(call.judge(columns, driver).into_iter().filter_map(|found| {
                self.annotation(rules, found.rule, &found.message, found.span, &found.fix)
            }));
        }
        if let Some(columns) = columns.filter(|_| {
            returns_rows && problems.is_empty() && !driver.does(Behaviour::SqlOnly, None)
        }) {
            let arms = || arms(&composed.sql);
            if let Some(typed) = self.row_type(&columns, arms, rules, &mut row) {
                answer["type"] = json!(typed);
            }
        }
        answer["sql"] = json!(composed.sql);
        answer["problems"] = json!(problems);
        (answer, row)
    }

    fn values_after_in(
        &self,
        variant: &Variant,
        composed: &Composed,
        driver: Driver,
        rules: &RuleConfig,
    ) -> Vec<Value> {
        let templates = &driver.templates;
        let Some([within, without]) = templates.in_list.filter(|_| !composed.mysql) else {
            return Vec::new();
        };
        let value = |expression: &Expression| {
            !expression.types.is_empty()
                && !expression.list
                && expression.token(templates.tokens).is_none()
        };
        variant
            .expressions
            .iter()
            .zip(&composed.before)
            .filter(|(expression, _)| value(expression))
            .filter_map(|(expression, found)| {
                let (keyword, form) = match found {
                    Before::In => ("IN", within),
                    Before::NotIn => ("NOT IN", without),
                    Before::Other => return None,
                };
                let message = format!("the driver sends this as one parameter, which PostgreSQL does not parse after `{keyword}`: use {form}");
                self.annotation(rules, Rule::RejectedQuery, &message, (expression.start, expression.end), &json!([]))
            })
            .collect()
    }

    fn annotation(
        &self,
        rules: &RuleConfig,
        rule: Rule,
        message: &str,
        (start, end): (usize, usize),
        fix: &Value,
    ) -> Option<Value> {
        let severity = rules.severity(rule);
        (severity != Severity::Ignore).then(|| {
            let autofix = self.enforce == Enforce::Fix && fix.as_array().is_some_and(|edits| !edits.is_empty());
            json!({"rule": rule.name(), "message": message, "severity": severity.as_str(), "start": start, "end": end, "fix": fix, "autofix": autofix})
        })
    }

    fn row_type(
        &self,
        columns: &[Value],
        arms: impl FnOnce() -> Vec<Vec<String>>,
        rules: &RuleConfig,
        row: &mut Vec<Value>,
    ) -> Option<String> {
        let target = &self.target;
        let names: Vec<&str> = columns
            .iter()
            .map(|c| c["name"].as_str().unwrap_or_default())
            .collect();
        let fields: Vec<String> = names
            .iter()
            .map(|name| field(target.field_transform.as_deref(), name))
            .collect();
        let keys: Vec<String> = fields.iter().map(|field| key(field)).collect();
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
        let wrap = |core: String, union: bool| match &target.transform {
            Some(transform) if union => transform.replace("{type}", &format!("({core})")),
            Some(transform) => transform.replace("{type}", &core),
            None => core,
        };
        let types: Vec<String> = columns
            .iter()
            .map(|c| c["type"].as_str().unwrap_or("unknown").to_string())
            .collect();
        let typed = unique.then(|| wrap(object_type(&keys, &types), false));
        if target.skip_type_annotations {
            return typed;
        }
        let tag = (self.tag.start, self.tag.end);
        let Some(typed) = typed else {
            let (first, second, key) = shared?;
            let message =
                format!("Columns `{first}` and `{second}` both become the key `{key}`: alias one");
            row.extend(self.annotation(rules, Rule::DuplicateColumn, &message, tag, &json!([])));
            return None;
        };
        let inner = self.type_arguments.as_ref().map(|w| w.inner.as_deref());
        let flat = inner
            .flatten()
            .is_some_and(|inner| normalized(inner) == normalized(&typed));
        let arms = match flat || inner.is_some_and(|inner| inner.is_none()) {
            true => Arms::new(Vec::new()),
            false => Arms::new(arms()),
        };
        let typed = match arms.union(&keys) {
            Some((union, many)) => wrap(union, many),
            None => typed,
        };
        let unwrapped = |inner: &str| {
            let (before, after) = target
                .transform
                .as_deref()
                .map_or(Some(("", "")), |transform| transform.split_once("{type}"))?;
            let core = inner
                .strip_prefix(&normalized(before))?
                .strip_suffix(&normalized(after))?;
            Some(
                core.strip_prefix('(')
                    .and_then(|core| core.strip_suffix(')'))
                    .unwrap_or(core)
                    .to_string(),
            )
        };
        let annotate = |start: usize, end: usize| json!([{"start": start, "end": end, "replacement": format!("<{typed}>"), "title": format!("Annotate the row type {typed}")}]);
        match &self.type_arguments {
            None => row.extend(self.annotation(
                rules,
                Rule::StaleRewrite,
                &format!("Query is missing its row type: {typed}"),
                tag,
                &annotate(self.tag.end, self.tag.end),
            )),
            Some(written) => {
                let found = written.inner.as_deref().map(|inner| match &arms.merged {
                    merged if merged.is_empty() => {
                        self.judge(inner, &typed, &names, &fields, columns)
                    }
                    _ if unwrapped(&normalized(inner))
                        .is_some_and(|core| arms.covered_by(&keys, &core)) =>
                    {
                        Vec::new()
                    }
                    _ => vec![(
                        Rule::ColumnTypeMismatch,
                        format!("Row type does not match the query: expected {typed}"),
                    )],
                });
                let reported = found
                    .into_iter()
                    .flatten()
                    .filter(|(rule, _)| rules.severity(*rule) != Severity::Ignore);
                let mut fix = Some(annotate(written.start, written.end));
                for (rule, message) in reported {
                    let edits = fix.take().unwrap_or_else(|| json!([]));
                    row.extend(self.annotation(
                        rules,
                        rule,
                        &message,
                        (written.start, written.end),
                        &edits,
                    ));
                }
            }
        }
        Some(typed)
    }

    fn judge(
        &self,
        inner: &str,
        typed: &str,
        names: &[&str],
        fields: &[String],
        columns: &[Value],
    ) -> Vec<(Rule, String)> {
        if normalized(inner) == normalized(typed) {
            return Vec::new();
        }
        let (before, after) = self
            .target
            .transform
            .as_deref()
            .and_then(|transform| transform.split_once("{type}"))
            .unwrap_or_default();
        let written = object(inner).filter(|(prefix, _, suffix)| {
            normalized(prefix) == normalized(before) && normalized(suffix) == normalized(after)
        });
        let Some((_, written, _)) = written else {
            return vec![(
                Rule::ColumnTypeMismatch,
                format!("Row type does not match the query: expected {typed}"),
            )];
        };
        let by_key: std::collections::HashMap<&str, &str> = written
            .iter()
            .map(|(key, wrote)| (key.as_str(), wrote.as_str()))
            .collect();
        let mut found = Vec::new();
        for ((name, field), column) in names.iter().zip(fields).zip(columns) {
            let expected = column["type"].as_str().unwrap_or("unknown");
            let Some(wrote) = by_key.get(field.as_str()) else {
                found.push((
                    Rule::ColumnNameMismatch,
                    format!("column `{name}` has no key `{field}` in the row type"),
                ));
                continue;
            };
            let (want, have) = (union(&unimported(expected)), union(&unimported(wrote)));
            match (want.types == have.types, want.null, have.null) {
                (false, _, _) => found.push((
                    Rule::ColumnTypeMismatch,
                    format!(
                        "column `{name}` is {expected}, but `{field}` in the row type is {wrote}"
                    ),
                )),
                (true, true, false) => found.push((Rule::NullableMismatch, format!("column `{name}` can be NULL, but `{field}` in the row type is {wrote}: use {expected}"))),
                (true, false, null) if null || have.undefined => found.push((Rule::RedundantOptional, format!("column `{name}` is never NULL: `{field}` in the row type can be {expected}"))),
                _ => {}
            }
        }
        let fields: std::collections::HashSet<&str> = fields.iter().map(String::as_str).collect();
        for (key, _) in written
            .iter()
            .filter(|(key, _)| !fields.contains(key.as_str()))
        {
            found.push((
                Rule::ColumnNameMismatch,
                format!("`{key}` in the row type matches no column of the query"),
            ));
        }
        found
    }
}

fn listed(written: &str) -> Option<String> {
    let written = written.trim();
    let element = written
        .strip_prefix("Array<")
        .or_else(|| written.strip_prefix("ReadonlyArray<"))?
        .strip_suffix('>')?
        .trim();
    let one = |text: &str| split_top(text, &['|', '&']).len() == 1;
    one(written).then(|| match one(element) {
        true => format!("{element}[]"),
        false => format!("({element})[]"),
    })
}

fn unimported(ts: &str) -> String {
    let mut parts = ts.split("import(\"");
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |text, part| {
        text + part.split_once("\").").map_or(part, |(_, name)| name)
    })
}

fn object_type(keys: &[String], types: &[String]) -> String {
    match keys.is_empty() {
        true => "Record<string, never>".to_string(),
        false => {
            let members: Vec<String> = keys
                .iter()
                .zip(types)
                .map(|(key, ts)| format!("{key}: {ts}"))
                .collect();
            format!("{{ {} }}", members.join("; "))
        }
    }
}

struct Arms {
    each: Vec<Vec<String>>,
    merged: Vec<(Vec<String>, Vec<usize>)>,
}

impl Arms {
    fn new(each: Vec<Vec<String>>) -> Self {
        let mut unique: Vec<Vec<String>> = Vec::with_capacity(each.len());
        for arm in each {
            if !unique.contains(&arm) {
                unique.push(arm);
            }
        }
        let literal = |ts: &str| ts.starts_with('\'');
        let mut merged: Vec<(Vec<String>, Vec<usize>, Option<usize>)> = Vec::new();
        for (index, arm) in unique.iter().enumerate() {
            let group = merged.iter_mut().find_map(|(types, covers, varying)| {
                let mut differ = types
                    .iter()
                    .zip(arm)
                    .enumerate()
                    .filter(|(_, (ours, theirs))| ours != theirs)
                    .map(|(i, _)| i);
                let at = differ.next()?;
                let fits = differ.next().is_none()
                    && varying.is_none_or(|v| v == at)
                    && literal(&types[at])
                    && literal(&arm[at]);
                fits.then_some((types, covers, varying, at))
            });
            match group {
                Some((types, covers, varying, at)) => {
                    types[at] = format!("{} | {}", types[at], arm[at]);
                    covers.push(index);
                    *varying = Some(at);
                }
                None => merged.push((arm.clone(), vec![index], None)),
            }
        }
        Arms {
            each: unique,
            merged: merged
                .into_iter()
                .map(|(types, covers, _)| (types, covers))
                .collect(),
        }
    }

    fn union(&self, keys: &[String]) -> Option<(String, bool)> {
        let members: Vec<String> = self
            .merged
            .iter()
            .map(|(types, _)| object_type(keys, types))
            .collect();
        (!members.is_empty()).then(|| (members.join(" | "), members.len() > 1))
    }

    fn covered_by(&self, keys: &[String], written: &str) -> bool {
        let members: Vec<&str> = split_top(written, &['|']);
        let has =
            |types: &[String]| members.contains(&normalized(&object_type(keys, types)).as_str());
        !self.each.is_empty()
            && self.each.iter().enumerate().all(|(index, arm)| {
                has(arm)
                    || self
                        .merged
                        .iter()
                        .any(|(types, covers)| covers.contains(&index) && has(types))
            })
    }
}

fn depth_scan(text: &str, mut each: impl FnMut(usize, char, usize) -> bool) {
    let (mut depth, mut quote, mut previous) = (0usize, None, ' ');
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        let arrow = previous == '=' && c == '>';
        previous = c;
        let level = match (quote, c) {
            (Some(_), '\\') => {
                chars.next();
                continue;
            }
            (Some(open), _) if c == open => {
                quote = None;
                continue;
            }
            (Some(_), _) => continue,
            (None, '\'' | '"' | '`') => {
                quote = Some(c);
                continue;
            }
            (None, '(' | '[' | '{' | '<') => {
                depth += 1;
                depth - 1
            }
            (None, ')' | ']' | '}' | '>') if !arrow => {
                depth = depth.saturating_sub(1);
                depth
            }
            (None, _) => depth,
        };
        if !each(at, c, level) {
            return;
        }
    }
}

fn split_top<'a>(text: &'a str, separators: &[char]) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut from = 0;
    depth_scan(text, |at, c, depth| {
        if depth == 0 && separators.contains(&c) {
            parts.push(&text[from..at]);
            from = at + c.len_utf8();
        }
        true
    });
    parts.push(&text[from..]);
    parts
}

type Members = Vec<(String, String)>;

fn object(text: &str) -> Option<(&str, Members, &str)> {
    let mut open = None;
    let mut close = None;
    depth_scan(text, |at, c, depth| {
        match (c, open) {
            ('{', None) => open = Some((at, depth)),
            ('}', Some((_, level))) if depth == level => {
                close = Some(at);
                return false;
            }
            _ => {}
        }
        true
    });
    let ((open, _), close) = (open?, close?);
    let mut members = Vec::new();
    for member in split_top(&text[open + 1..close], &[';', ',', '\n']) {
        let member = member.trim();
        if member.is_empty() {
            continue;
        }
        let [key, value] = split_top(member, &[':'])[..] else {
            return None;
        };
        let key = key.trim();
        let key = key.strip_prefix("readonly ").unwrap_or(key).trim();
        let (key, optional) = key
            .strip_suffix('?')
            .map_or((key, false), |key| (key, true));
        let key = key
            .strip_prefix(['\'', '"'])
            .and_then(|quoted| quoted.strip_suffix(['\'', '"']))
            .unwrap_or(key);
        let value = value.trim();
        let value = match optional {
            true => format!("{value} | undefined"),
            false => value.to_string(),
        };
        members.push((key.to_string(), value));
    }
    Some((&text[..open], members, &text[close + 1..]))
}

struct Union {
    types: std::collections::BTreeSet<String>,
    null: bool,
    undefined: bool,
}

fn union(text: &str) -> Union {
    let mut types: std::collections::BTreeSet<String> = split_top(text, &['|'])
        .into_iter()
        .map(normalized)
        .filter(|part| !part.is_empty())
        .collect();
    let null = types.remove("null");
    let undefined = types.remove("undefined");
    Union {
        types,
        null,
        undefined,
    }
}

fn problem(variant: &Variant, composed: &Composed, found: &Value) -> Value {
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
            let replacement = edit["replacement"].as_str().unwrap_or_default();
            json!({"start": start, "end": end, "replacement": replacement, "title": format!("Replace with `{replacement}`")})
        })
        .collect();
    let (start, end) = match found["param"].as_u64().and_then(|n| {
        variant
            .expressions
            .get(usize::try_from(n).ok()?.checked_sub(1)?)
    }) {
        Some(expression) => (expression.start, expression.end),
        None => (start, end),
    };
    json!({"rule": found["rule"], "message": found["message"], "severity": found["severity"], "start": start, "end": end, "fix": fix, "autofix": false})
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

fn sent(
    member: &Member,
    sql_type: Option<&str>,
    driver: Driver,
    composed: &Composed,
) -> Option<Sent> {
    let spelled = sql_type.unwrap_or_default();
    let spelled = match spelled.ends_with(')') {
        true => spelled.split_once('(').map_or(spelled, |(name, _)| name),
        false => spelled,
    };
    let name = spelled.trim();
    let does = |behaviour| driver.does(behaviour, None);
    let title = driver.title;
    let value = match member {
        Member::Null(_) => return Some(Sent::Null),
        Member::Undefined(_) if does(Behaviour::UndefinedIsNull) => return Some(Sent::Null),
        _ if composed.mysql || !does(Behaviour::SendsText) => return None,
        Member::Date(_) if does(Behaviour::RefusesDates) => {
            return Some(Sent::Error(format!(
                "is a Date, which {title} does not send"
            )))
        }
        Member::Undefined(_) => {
            return Some(Sent::Error(format!(
                "is undefined, which {title} does not send"
            )))
        }
        Member::Date(_) => None,
        Member::String(value) | Member::Number(value) | Member::Bigint(value) => {
            Some(value.clone())
        }
        Member::Boolean(value) => Some(value.to_string()),
    };
    if does(Behaviour::SerializesJson) && matches!(name, "JSON" | "JSONB") {
        return Some(match (member, value) {
            (Member::Bigint(value), _) => {
                Sent::Error(format!("is {value}n, which {title} cannot send as JSON"))
            }
            (Member::String(value), _) => Sent::Text(json!(value).to_string()),
            (_, Some(value)) => Sent::Text(value),
            (_, None) => Sent::Text(json!(AT).to_string()),
        });
    }
    if does(Behaviour::SerializesBooleans) && name == "BOOLEAN" {
        return None;
    }
    if let (true, "DATE" | "TIMESTAMP" | "TIMESTAMPTZ", Member::Number(value)) =
        (does(Behaviour::SerializesDates), name, member)
    {
        let readable = value.parse::<f64>().is_ok_and(|ms| ms.abs() <= 8.64e15);
        return (!readable)
            .then(|| Sent::Error(format!("is {value}, which {title} cannot read as a date")));
    }
    Some(Sent::Text(value.unwrap_or_else(|| {
        match does(Behaviour::DatesWithOffset) {
            true => AT.replace('Z', "+00:00"),
            false => AT.to_string(),
        }
    })))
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
    let mut rest = name;
    while let Some(at) = rest.find('_') {
        out.push_str(&rest[..at]);
        let run = rest[at..].trim_start_matches('_');
        match run.chars().next() {
            Some(c @ ('a'..='z' | '0'..='9')) => {
                out.push(c.to_ascii_uppercase());
                rest = &run[1..];
            }
            _ => {
                out.push_str(&rest[at..rest.len() - run.len()]);
                rest = run;
            }
        }
    }
    out + rest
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
