//! The row and parameter types a Go host declares for a query, judged against its answer.

use serde::Deserialize;
use serde_json::{json, Value};
use sqlty_sql::placeholders::has_double_colon;

/// What a Go host declares for a query: its row type and the parameters of `P`.
#[derive(Default, Deserialize)]
pub struct Declared {
    #[serde(default)]
    row: Option<Row>,
    #[serde(default)]
    signature: Option<Signature>,
    #[serde(default)]
    call: Option<Call>,
}

#[derive(Deserialize)]
struct Call {
    #[serde(default)]
    args: Option<usize>,
    #[serde(default)]
    named: bool,
    #[serde(default)]
    typed: bool,
    #[serde(default)]
    driver: String,
}

#[derive(Deserialize)]
struct Row {
    name: String,
    #[serde(default)]
    none: bool,
    #[serde(default)]
    value: Option<Field>,
    #[serde(default)]
    fields: Vec<Field>,
    #[serde(default)]
    library: Option<Library>,
}

#[derive(Deserialize)]
struct Library {
    name: String,
    example: String,
    #[serde(default)]
    slice: Option<bool>,
    #[serde(default)]
    judged: bool,
}

#[derive(Deserialize)]
struct Field {
    name: String,
    #[serde(default)]
    column: String,
    #[serde(default)]
    tagged: bool,
    #[serde(rename = "type")]
    spelled: String,
    base: String,
    #[serde(default)]
    names: Vec<String>,
    #[serde(default)]
    full: String,
    #[serde(default)]
    interface: bool,
    #[serde(default)]
    custom: bool,
    #[serde(default)]
    nullable: bool,
    #[serde(default)]
    pointer: bool,
    #[serde(default)]
    whole: bool,
    #[serde(default)]
    elem: Option<Box<Field>>,
    #[serde(default)]
    exported: Option<Vec<Field>>,
    #[serde(default)]
    at: Option<usize>,
    #[serde(default)]
    star: Option<(usize, usize)>,
}

#[derive(Deserialize)]
struct Signature {
    name: String,
    #[serde(default)]
    params: Option<Vec<Field>>,
}

struct Judge {
    database: String,
    found: Vec<Value>,
    scanned: Vec<Value>,
}

/// Add to `answer`, a Go `query` answer, the problems of what `declared` says of it as
/// `judged`, each with its `fix` edits in the host's offsets, and, per struct field matched to
/// a column, `scanned`: its `field` index and whether the column is `nullable`. A `call` passes
/// a plain string query: without a `schema` it is not checked, and with one its placeholders
/// are judged against the call's arguments. A `typed` call passes a `sqlty.SQL` query: the
/// problems of how it binds the placeholders of `sql` are `bound`, and when it cannot bind
/// them at all the answer is `unbound` and the row is not judged.
pub fn judge(answer: &mut Value, declared: &Declared, schema: bool, sql: &str) {
    let typed = declared.call.as_ref().filter(|call| call.typed);
    if declared.call.is_some() && typed.is_none() && !schema {
        answer["diagnostics"] = json!([]);
        return;
    }
    if declared.row.is_none() && declared.signature.is_none() && declared.call.is_none() {
        return;
    }
    let mut judge = Judge {
        database: answer["database"].as_str().unwrap_or_default().to_string(),
        found: Vec::new(),
        scanned: Vec::new(),
    };
    let rejected = answer["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|d| d["rule"] == "rejected-query");
    let params: Vec<&Value> = answer["params"].as_array().into_iter().flatten().collect();
    let sqlite = answer["dialect"] == "sqlite";
    let mut bound = None;
    if let Some(call) = typed {
        let binds = rejected || judge.binds(call, &params, sqlite);
        if binds && call.named && has_double_colon(sql) {
            let driver = &call.driver;
            judge.report("param-type-mismatch", &format!("{driver} reads :: as an escaped `:`, so the query's :: casts reach the database as `:`: use CAST(x AS type)"), None);
        }
        let found = std::mem::take(&mut judge.found);
        if !binds {
            answer["bound"] = Value::Array(found);
            answer["unbound"] = json!(true);
            return;
        }
        bound = Some(found);
    }
    let columns: Vec<&Value> = answer["columns"].as_array().into_iter().flatten().collect();
    let rows = answer["returns_rows"] == true;
    if rows && answer["columns"].is_null() {
        if let Some(bound) = bound {
            answer["bound"] = Value::Array(bound);
        }
        return;
    }
    if let Some(row) = &declared.row {
        match &row.library {
            Some(library) if rows => judge.scanned_by(row, library, &columns),
            Some(_) => {}
            None => judge.row(row, rows, &columns),
        }
    }
    if let Some(signature) = declared.signature.as_ref().filter(|_| !rejected) {
        judge.params(signature, &params);
    }
    if let Some(call) = declared
        .call
        .as_ref()
        .filter(|_| !rejected && typed.is_none())
    {
        judge.call(call, &params, sqlite);
    }
    let (found, scanned) = (judge.found, judge.scanned);
    answer["judged"] = json!(found);
    answer["scanned"] = json!(scanned);
    if let Some(bound) = bound {
        answer["bound"] = Value::Array(bound);
    }
}

impl Judge {
    fn report(&mut self, rule: &str, message: &str, fix: Option<Value>) {
        self.found.push(json!({"rule": rule, "message": message, "fix": fix.map_or_else(Vec::new, |fix| vec![fix])}));
    }

    fn row(&mut self, row: &Row, rows: bool, columns: &[&Value]) {
        let name = &row.name;
        if row.none {
            if rows {
                self.report(
                    "column-count-mismatch",
                    &format!(
                        "query returns {} columns, but its row type is sqlty.NoRows",
                        columns.len()
                    ),
                    None,
                );
            }
            return;
        }
        if !rows {
            self.report(
                "row-type-without-rows",
                &format!("statement returns no rows: use sqlty.NoRows for {name}"),
                None,
            );
            return;
        }
        if let Some(value) = &row.value {
            match columns {
                [column] => self.field(column, &value.name, value),
                _ => self.report(
                    "column-count-mismatch",
                    &format!(
                        "query returns {} columns, but its row type {name} is one value",
                        columns.len()
                    ),
                    None,
                ),
            }
            return;
        }
        if columns.iter().any(|c| c["name"] == "*") {
            return;
        }
        let mut scanned: Vec<Option<&Field>> = vec![None; columns.len()];
        for (index, field) in row.fields.iter().enumerate() {
            let Some(i) = column_for(columns, field) else {
                self.report(
                    "column-name-mismatch",
                    &format!(
                        "{name}.{} matches no column of the query (looked for `{}`)",
                        field.name,
                        wanted(field)
                    ),
                    None,
                );
                continue;
            };
            let column = columns[i];
            if let Some(previous) = scanned[i] {
                self.report(
                    "column-name-mismatch",
                    &format!(
                        "{name}.{} is never scanned: {}, after it, also matches column `{}`",
                        previous.name,
                        field.name,
                        text(column, "name")
                    ),
                    None,
                );
            }
            scanned[i] = Some(field);
            if let Some(nullable) = column["nullable"].as_bool() {
                self.scanned
                    .push(json!({"field": index, "nullable": nullable}));
            }
            self.field(column, &format!("{name}.{}", field.name), field);
        }
        for (column, field) in columns.iter().zip(&scanned) {
            if field.is_none() {
                self.report(
                    "column-name-mismatch",
                    &format!("column `{}` has no field in {name}", text(column, "name")),
                    None,
                );
            }
        }
    }

    fn scanned_by(&mut self, row: &Row, library: &Library, columns: &[&Value]) {
        let name = &row.name;
        if library.slice == Some(false) {
            self.report(
                "column-count-mismatch",
                &format!(
                    "{}.Select scans rows into a slice, not {name}",
                    library.name
                ),
                None,
            );
            return;
        }
        if let Some(value) = &row.value {
            match columns {
                [column] if library.judged => self.field(column, name, value),
                [_] => {}
                _ if library.judged => self.report(
                    "column-count-mismatch",
                    &format!(
                        "query returns {} columns, but {} scans one value into {name}",
                        columns.len(),
                        library.name
                    ),
                    None,
                ),
                _ => {}
            }
            return;
        }
        if columns.iter().any(|c| c["name"] == "*") {
            return;
        }
        for column in columns {
            let column_name = text(column, "name");
            match row.fields.iter().find(|field| field.column == column_name) {
                None => self.report(
                    "column-name-mismatch",
                    &format!(
                        "column `{column_name}` has no field in {name}, as {} names fields (`{}`)",
                        library.name, library.example
                    ),
                    None,
                ),
                Some(field) if library.judged => {
                    self.field(column, &format!("{name}.{}", field.name), field);
                }
                Some(_) => {}
            }
        }
    }

    fn field(&mut self, column: &Value, name: &str, field: &Field) {
        let column_name = text(column, "name");
        let (spelled, base) = (&field.spelled, &field.base);
        if column["nullable"] == true && !field.nullable {
            let fix = field
                .at
                .map(|at| edit(at, at, "*", &format!("Change {name} to *{spelled}")));
            self.report(
                "nullable-mismatch",
                &format!(
                    "column `{column_name}` can be NULL, but {name} is {spelled}: use *{spelled}"
                ),
                fix,
            );
        }
        if field.pointer && column["nullable"] == false {
            let fix = field
                .star
                .map(|(start, end)| edit(start, end, "", &format!("Change {name} to {base}")));
            self.report(
                "redundant-optional",
                &format!("column `{column_name}` is never NULL: {name} can be {base}"),
                fix,
            );
        }
        match (column["configured"].as_str(), column["fields"].as_array()) {
            (Some(configured), _) if !fits_override(field, configured) => {
                let short = configured
                    .rsplit_once('/')
                    .map_or(configured, |(_, short)| short);
                self.report(
                    "column-type-mismatch",
                    &format!("column `{column_name}` is {short} in [types], but {name} is {base}"),
                    None,
                );
            }
            (None, Some(fields)) => self.composite(column, fields, name, field),
            (None, None)
                if let Some(types) = column["types"]
                    .as_array()
                    .filter(|_| !accepts(field, column)) =>
            {
                let types: Vec<&str> = types.iter().filter_map(Value::as_str).collect();
                self.report(
                    "column-type-mismatch",
                    &format!(
                        "column `{column_name}` is {} in {}, but {name} is {base}: use {} in Go",
                        text(column, "sql_type"),
                        self.database,
                        types.join(" or ")
                    ),
                    None,
                );
            }
            _ => {}
        }
    }

    fn composite(&mut self, column: &Value, fields: &[Value], name: &str, field: &Field) {
        let column_name = text(column, "name");
        let mut sql_type = text(column, "sql_type");
        let mut at = field;
        while let Some(inner) = sql_type
            .strip_prefix("ARRAY<")
            .and_then(|t| t.strip_suffix('>'))
        {
            let Some(elem) = at.elem.as_deref() else {
                break;
            };
            (sql_type, at) = (inner, elem);
        }
        let exported = at
            .exported
            .as_ref()
            .filter(|_| !at.whole && !sql_type.starts_with("ARRAY<"));
        let Some(exported) = exported else {
            if !(at.interface
                || at.custom
                || at.names.iter().any(|n| n == "string" || n == "[]byte"))
            {
                self.report("column-type-mismatch", &format!("column `{column_name}` is {} in {}, but {name} is {}: use a struct of its fields, string or []byte in Go", text(column, "sql_type"), self.database, at.base), None);
            }
            return;
        };
        if exported.len() != fields.len() {
            self.report("column-count-mismatch", &format!("composite {sql_type} has {} fields, but {} has {} exported fields, scanned in order", fields.len(), at.base, exported.len()), None);
            return;
        }
        for (inner, part) in fields.iter().zip(exported) {
            let mut inner = inner.clone();
            inner["name"] = json!(format!("{column_name}.{}", text(&inner, "name")));
            self.field(&inner, &format!("{}.{}", at.base, part.name), part);
        }
    }

    fn binds(&mut self, call: &Call, params: &[&Value], sqlite: bool) -> bool {
        let named = params.iter().any(|p| p["name"].is_string());
        let numbered = params.iter().any(|p| !p["name"].is_string());
        if call.named && numbered {
            self.report("param-count-mismatch", "sqlx's Named functions bind :name placeholders, but the query numbers its parameters", None);
            return false;
        }
        if !call.named && named && !sqlite {
            self.report(
                "param-count-mismatch",
                "the query has :name placeholders, which only sqlx's Named functions bind",
                None,
            );
            return false;
        }
        true
    }

    fn call(&mut self, call: &Call, params: &[&Value], sqlite: bool) {
        if !self.binds(call, params, sqlite) {
            return;
        }
        let named = params.iter().any(|p| p["name"].is_string());
        let Some(args) = call.args.filter(|_| !call.named && !named) else {
            return;
        };
        let count = params
            .iter()
            .filter_map(|p| p["index"].as_u64())
            .max()
            .unwrap_or_default();
        if usize::try_from(count).ok() != Some(args) {
            self.report(
                "param-count-mismatch",
                &format!("query takes {count} parameters, {args} given"),
                None,
            );
        }
    }

    fn params(&mut self, signature: &Signature, params: &[&Value]) {
        let name = &signature.name;
        let Some(declared) = &signature.params else {
            self.report(
                "params-type-mismatch",
                &format!("P of sqlty.SQL is {name}, not a func type such as func(id int64)"),
                None,
            );
            return;
        };
        let count = params
            .iter()
            .filter_map(|p| p["index"].as_u64())
            .max()
            .unwrap_or_default();
        if usize::try_from(count).ok() != Some(declared.len()) {
            self.report(
                "param-count-mismatch",
                &format!(
                    "query takes {count} parameters, but P {name} has {}",
                    declared.len()
                ),
                None,
            );
            return;
        }
        for param in params {
            let Some(field) = param["index"]
                .as_u64()
                .and_then(|i| declared.get(usize::try_from(i).ok()?.checked_sub(1)?))
            else {
                continue;
            };
            let (placeholder, spelled) = (text(param, "placeholder"), &field.spelled);
            if let Some(configured) = param["configured"].as_str() {
                if !fits_override(field, configured) {
                    let short = configured
                        .rsplit_once('/')
                        .map_or(configured, |(_, short)| short);
                    self.report("param-type-mismatch", &format!("parameter {placeholder} is {short} in [types], but `{}` in P is {spelled}", field.name), None);
                }
            } else if let Some(types) = param["types"].as_array().filter(|_| !accepts(field, param))
            {
                let types: Vec<&str> = types.iter().filter_map(Value::as_str).collect();
                self.report("param-type-mismatch", &format!("parameter {placeholder} is {} in {}, but `{}` in P is {spelled}: use {} in Go", text(param, "sql_type"), self.database, field.name, types.join(" or ")), None);
            }
        }
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn edit(start: usize, end: usize, replacement: &str, title: &str) -> Value {
    json!({"start": start, "end": end, "replacement": replacement, "title": title})
}

fn accepts(field: &Field, column: &Value) -> bool {
    let types = column["types"].as_array().into_iter().flatten();
    field.interface
        || field.custom
        || types
            .filter_map(Value::as_str)
            .any(|t| field.names.iter().any(|n| n == t))
}

fn fits_override(field: &Field, configured: &str) -> bool {
    field.interface || field.full == configured || field.names.iter().any(|n| n == configured)
}

fn wanted(field: &Field) -> String {
    if field.tagged {
        return field.column.clone();
    }
    let mut out = String::new();
    let mut previous: Option<char> = None;
    for c in field.column.chars() {
        if c.is_uppercase() && previous.is_some_and(|p| !p.is_uppercase()) {
            out.push('_');
        }
        out.extend(c.to_lowercase());
        previous = Some(c);
    }
    out
}

fn column_for(columns: &[&Value], field: &Field) -> Option<usize> {
    if field.tagged {
        if let Some(i) = columns.iter().position(|c| text(c, "name") == field.column) {
            return Some(i);
        }
        return columns
            .iter()
            .position(|c| text(c, "name").to_lowercase() == field.column.to_lowercase());
    }
    let normal = |s: &str| s.replace('_', "").to_lowercase();
    columns
        .iter()
        .position(|c| normal(text(c, "name")) == normal(&field.column))
}
