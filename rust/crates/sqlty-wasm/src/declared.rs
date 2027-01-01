//! The row and parameter types a Go host declares for a query, judged against its answer.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{json, Value};
use sqlty_python::utf16::Utf16;
use sqlty_sql::analyzer::{route, ColumnType, SchemaData, SqlDialect};
use sqlty_sql::placeholders::{has_double_colon, pgx_names, Rewritten};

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

#[derive(Default, Deserialize)]
struct Call {
    #[serde(default)]
    args: Option<usize>,
    #[serde(default)]
    named: bool,
    #[serde(default)]
    typed: bool,
    #[serde(default)]
    driver: String,
    #[serde(default)]
    bound: Option<Bound>,
}

#[derive(Deserialize)]
#[serde(tag = "by", rename_all = "kebab-case")]
enum Bound {
    Pgx(Pgx),
    SqlNamed { names: Vec<String> },
}

#[derive(Deserialize)]
struct Pgx {
    of: String,
    #[serde(default)]
    strict: bool,
    #[serde(default)]
    names: Option<Vec<String>>,
    #[serde(default)]
    after: usize,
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
    binds: Option<Vec<Option<u64>>>,
}

/// The answer `query` gives for `sql`, read as pgx sends it when `declared` runs it with pgx's
/// named arguments, or declares parameters for a query that names its placeholders `@name`
/// and numbers none (`r[hosts.go.placeholders.pgx]`, PostgreSQL and CockroachDB only): offsets stay in `sql`,
/// each parameter answers its `name`, and `pgx` says whether `sql` also numbers placeholders.
pub fn ask(
    declared: &Declared,
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
    query: impl FnOnce(&str) -> Value,
) -> Value {
    let postgres = || {
        matches!(
            route(sql, dialect, schema).0.parse(),
            Ok(SqlDialect::Postgres(_))
        )
    };
    let Some(rewritten) = declared.pgx(sql).filter(|_| postgres()) else {
        return query(sql);
    };
    let mut answer = query(&rewritten.text);
    let numbered = numbers(sql, &rewritten);
    let units = Utf16::new(sql);
    let (mut original, mut respelled) = (0, 0);
    let edits: Vec<Respelled> = rewritten
        .numbered
        .iter()
        .map(|(at, number)| {
            let start = units.at(at.start);
            let new_start = respelled + start - original;
            let edit = Respelled {
                start,
                len: at.len(),
                new_start,
                new_len: number.to_string().len() + 1,
            };
            (original, respelled) = (start + edit.len, new_start + edit.new_len);
            edit
        })
        .collect();
    let respell = |spanned: &mut Value| {
        for key in ["start", "end"] {
            if let Some(at) = spanned[key]
                .as_u64()
                .and_then(|at| usize::try_from(at).ok())
            {
                spanned[key] = json!(written(&edits, at));
            }
        }
    };
    for diagnostic in answer
        .get_mut("diagnostics")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        respell(diagnostic);
        diagnostic
            .get_mut("fix")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .for_each(respell);
    }
    for param in answer
        .get_mut("params")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let index = param["index"]
            .as_u64()
            .and_then(|i| usize::try_from(i).ok());
        let name = index.and_then(|i| rewritten.names.get(i.checked_sub(1)?)?.as_deref());
        if let Some(name) = name {
            param["placeholder"] = json!(format!("@{name}"));
        }
        param["name"] = json!(name);
    }
    let pgx = json!({ "numbered": numbered });
    answer
        .as_object_mut()
        .map(|object| object.insert("pgx".to_string(), pgx));
    answer
}

struct Respelled {
    start: usize,
    len: usize,
    new_start: usize,
    new_len: usize,
}

fn written(edits: &[Respelled], at: usize) -> usize {
    let before = edits.partition_point(|edit| edit.new_start <= at);
    let Some(edit) = before.checked_sub(1).and_then(|i| edits.get(i)) else {
        return at;
    };
    if at < edit.new_start + edit.new_len {
        return edit.start;
    }
    edit.start + edit.len + at - edit.new_start - edit.new_len
}

impl Declared {
    fn pgx(&self, sql: &str) -> Option<Rewritten> {
        let bound = self
            .call
            .as_ref()
            .is_some_and(|call| matches!(call.bound, Some(Bound::Pgx { .. })));
        let typed = self
            .signature
            .as_ref()
            .and_then(|signature| signature.params.as_ref())
            .is_some_and(|params| !params.is_empty());
        if !bound && !typed {
            return None;
        }
        let found = pgx_names(sql);
        let declares = typed && !found.names.is_empty() && !numbers(sql, &found);
        (bound || declares).then_some(found)
    }
}

fn numbers(sql: &str, rewritten: &Rewritten) -> bool {
    rewritten
        .numbered
        .iter()
        .any(|(at, _)| sql.as_bytes().get(at.start) == Some(&b'$'))
}

/// Add to `answer`, a Go `query` answer, the problems of what `declared` says of it as
/// `judged`, each with its `fix` edits in the host's offsets, and, per struct field matched to
/// a column, `scanned`: its `field` index and whether the column is `nullable`. A `call` passes
/// a plain string query: without a `schema` it is not checked, and with one its placeholders
/// are judged against the call's arguments. A `typed` call passes a `sqlty.SQL` query: the
/// problems of how it binds the placeholders of `sql` are `bound`, and when it cannot bind
/// them at all the answer is `unbound` and the row is not judged. A `call` with a `signature`
/// passes a `SQL[R, P]`: only its arguments are judged. Named arguments answer `binds`: per
/// name, the number of the parameter it binds.
pub fn judge(answer: &mut Value, declared: &Declared, schema: bool, sql: &str) {
    let typed = declared.call.as_ref().filter(|call| call.typed);
    if declared.call.is_some() && typed.is_none() && declared.signature.is_none() && !schema {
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
        binds: None,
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
    match (&declared.call, &declared.signature) {
        _ if rejected => {}
        (Some(call), _) if call.typed => {}
        (Some(call), signature) => judge.call(call, &params, answer, signature.is_some()),
        (None, Some(signature)) => judge.params(signature, &params),
        (None, None) => {}
    }
    let (found, scanned, binds) = (judge.found, judge.scanned, judge.binds);
    answer["judged"] = json!(found);
    answer["scanned"] = json!(scanned);
    if let Some(binds) = binds {
        answer["binds"] = json!(binds);
    }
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
        let mut sql_type = ColumnType::new(text(column, "sql_type"));
        let mut at = field;
        while let Some(inner) = sql_type.element() {
            let Some(elem) = at.elem.as_deref() else {
                break;
            };
            (sql_type, at) = (inner, elem);
        }
        let exported = at
            .exported
            .as_ref()
            .filter(|_| !at.whole && sql_type.element().is_none());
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
            self.report(
                "column-count-mismatch",
                &format!(
                    "composite {} has {} fields, but {} has {} exported fields, scanned in order",
                    sql_type.text(),
                    fields.len(),
                    at.base,
                    exported.len()
                ),
                None,
            );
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

    fn call(&mut self, call: &Call, params: &[&Value], answer: &Value, typed: bool) {
        let dialect = answer["dialect"].as_str().unwrap_or_default();
        match &call.bound {
            Some(Bound::Pgx(pgx)) => {
                let numbered = answer.pointer("/pgx/numbered") == Some(&Value::Bool(true));
                self.pgx(pgx, numbered, params);
            }
            Some(Bound::SqlNamed { .. }) | None if answer["pgx"].is_object() => self.report(
                "param-count-mismatch",
                "the query has @name placeholders, which only pgx's NamedArgs bind",
                None,
            ),
            Some(Bound::SqlNamed { names }) => self.sql_named(names, params, dialect),
            None if typed => {}
            None => self.positional(call, params, dialect == "sqlite"),
        }
    }

    fn pgx(&mut self, pgx: &Pgx, numbered: bool, params: &[&Value]) {
        let Pgx {
            of,
            strict,
            names,
            after,
        } = pgx;
        if numbered {
            self.report("param-count-mismatch", &format!("pgx rewrites only the @name placeholders of a query given {of}, so its numbered placeholders take the named values"), None);
        }
        if *after > 0 {
            self.report(
                "param-count-mismatch",
                &format!("pgx drops the {after} arguments after {of}"),
                None,
            );
        }
        let Some(names) = names.as_deref() else {
            return;
        };
        let used = placeholder_names(params);
        let (given, placeholders): (HashSet<&str>, HashSet<&str>) = (
            names.iter().map(String::as_str).collect(),
            used.iter().copied().collect(),
        );
        let outcome = if *strict {
            ": pgx fails"
        } else {
            " (pgx binds NULL)"
        };
        for name in used.iter().filter(|used| !given.contains(*used)) {
            self.report(
                "param-count-mismatch",
                &format!("`@{name}` has no value in {of}{outcome}"),
                None,
            );
        }
        for name in names
            .iter()
            .filter(|name| *strict && !placeholders.contains(name.as_str()))
        {
            self.report(
                "param-count-mismatch",
                &format!("`{name}` of {of} is not a placeholder of the query: pgx fails"),
                None,
            );
        }
        self.bind(names, params);
    }

    fn sql_named(&mut self, names: &[String], params: &[&Value], dialect: &str) {
        match dialect.parse() {
            Ok(SqlDialect::MySql(_)) => self.report(
                "param-count-mismatch",
                "go-sql-driver/mysql rejects sql.Named arguments",
                None,
            ),
            Ok(SqlDialect::Sqlite) => {
                let given: HashSet<&str> = names.iter().map(String::as_str).collect();
                for name in placeholder_names(params)
                    .iter()
                    .filter(|used| !given.contains(*used))
                {
                    self.report(
                        "param-count-mismatch",
                        &format!("parameter `{name}` has no sql.Named argument"),
                        None,
                    );
                }
                if params.iter().any(|p| !p["name"].is_string()) {
                    self.report("param-count-mismatch", "mattn/go-sqlite3 binds sql.Named arguments by name, so the query's `?` placeholders stay NULL", None);
                }
                self.bind(names, params);
            }
            Ok(SqlDialect::Postgres(_)) => {
                let given = Call {
                    args: Some(names.len()),
                    ..Call::default()
                };
                self.positional(&given, params, false);
                self.binds = Some((1..=names.len() as u64).map(Some).collect());
            }
            _ => {}
        }
    }

    fn bind(&mut self, names: &[String], params: &[&Value]) {
        let mut indexes: HashMap<&str, u64> = HashMap::new();
        for param in params {
            if let (Some(name), Some(index)) = (param["name"].as_str(), param["index"].as_u64()) {
                indexes.entry(name).or_insert(index);
            }
        }
        self.binds = Some(
            names
                .iter()
                .map(|name| indexes.get(name.as_str()).copied())
                .collect(),
        );
    }

    fn positional(&mut self, call: &Call, params: &[&Value], sqlite: bool) {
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

fn placeholder_names<'a>(params: &[&'a Value]) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    params
        .iter()
        .filter_map(|p| p["name"].as_str())
        .filter(|name| seen.insert(*name))
        .collect()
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
