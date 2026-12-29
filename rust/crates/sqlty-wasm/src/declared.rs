//! The row and parameter types a Go host declares for a query, judged against its answer.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{json, Value};
use sqlty_python::utf16::Utf16;
use sqlty_sql::analyzer::{
    expandable_placeholders, route, values_of_unknown_width, SchemaData, SqlDialect,
};
use sqlty_sql::placeholders::{has_double_colon, pgx_names, Rewritten};

use crate::naming::{Mapper, Part};

const COUNTS: [&str; 5] = [
    "argument-count-mismatch",
    "column-alias-count",
    "insert-missing-column",
    "insert-value-count",
    "set-column-count",
];

const WIDTHS: [&str; 2] = ["rejected-query", "unknown-column"];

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
    prepared: bool,
    #[serde(default)]
    lists: bool,
    #[serde(default)]
    spread: bool,
    #[serde(default)]
    styled: bool,
    #[serde(default)]
    driver: String,
    #[serde(default)]
    bound: Option<Bound>,
    #[serde(default)]
    given: Option<Vec<Given>>,
    #[serde(default)]
    at: Option<usize>,
}

#[derive(Deserialize)]
struct Given {
    #[serde(default)]
    path: Vec<Part>,
    #[serde(default)]
    mapper: Mapper,
    #[serde(rename = "type")]
    spelled: String,
    #[serde(default)]
    fits: Vec<usize>,
    #[serde(default)]
    at: Option<usize>,
    #[serde(default)]
    expands: Option<Expands>,
    #[serde(default)]
    also: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Expands {
    List,
    Pointer,
}

#[derive(Deserialize)]
#[serde(tag = "by", rename_all = "kebab-case")]
enum Bound {
    Pgx(Pgx),
    SqlNamed {
        names: Vec<String>,
    },
    Struct {
        of: String,
        tag: String,
        #[serde(default)]
        mapper: Mapper,
    },
    Map,
    Unfit {
        of: String,
    },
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
    #[serde(default)]
    structs: Vec<Vec<Field>>,
}

#[derive(Deserialize)]
struct Library {
    name: String,
    #[serde(default)]
    mapper: Mapper,
    #[serde(default)]
    at: Option<usize>,
    #[serde(default)]
    slice: Option<bool>,
    #[serde(default)]
    depth: Option<usize>,
    #[serde(default)]
    judged: bool,
}

#[derive(Deserialize)]
struct Field {
    name: String,
    #[serde(default)]
    column: String,
    #[serde(default)]
    path: Vec<Part>,
    #[serde(default)]
    mapper: Mapper,
    #[serde(default)]
    also: bool,
    #[serde(default)]
    kind: usize,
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
    exported: Option<usize>,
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

struct Read<'a> {
    sql: &'a str,
    dialect: &'a str,
    pgx: Option<bool>,
    params: Vec<&'a Value>,
    rejected: bool,
    known: bool,
}

struct Judge<'a> {
    structs: &'a [Vec<Field>],
    database: String,
    found: Vec<Value>,
    scanned: Vec<Value>,
    at: Option<usize>,
    constant: bool,
    library: bool,
}

/// The answer `query` gives for `sql`, read as pgx sends it when `declared` runs it with pgx's
/// named arguments, or declares parameters for a query that names its placeholders `@name`
/// and numbers none (`r[hosts.go.placeholders.pgx]`, PostgreSQL and CockroachDB only): offsets stay in `sql`,
/// each parameter answers its `name`, and `pgx` says whether `sql` also numbers placeholders.
/// A call that only passes arguments by position to a `SQL[R, P]` is judged by `P` alone, so
/// its `sql` is not read.
pub fn ask(
    declared: &Declared,
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
    query: impl FnOnce(&str) -> Value,
) -> Value {
    if declared.arguments_only(sql) {
        return json!({"returns_rows": false, "columns": [], "params": [], "diagnostics": []});
    }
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
    fn arguments_only(&self, sql: &str) -> bool {
        let positional = |call: &Call| !call.named && !call.styled && call.bound.is_none();
        self.row.is_none()
            && self.signature.is_some()
            && self.call.as_ref().is_some_and(positional)
            && !sql.contains('@')
    }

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
/// `judged`, each with its `fix` edits in the host's offsets and `at`, the offset of what it is
/// about when that is not the call or query, and, per struct field matched to a column,
/// `scanned`: its `field` index and whether the column is `nullable`. A `call` without a
/// `signature` passes a constant query: without a `schema` it is not checked. One with a
/// `signature` passes a `SQL[R, P]`: its arguments are judged against `P`. When a call cannot
/// bind the placeholders of `sql`, neither its arguments nor its row is judged. A call that expands
/// `lists` may give a `(?)` any number of values.
pub fn judge(answer: &mut Value, declared: &Declared, schema: bool, sql: &str) {
    let constant = declared.call.is_some() && declared.signature.is_none();
    if constant && !schema {
        answer["diagnostics"] = json!([]);
        return;
    }
    if declared.row.is_none() && declared.signature.is_none() && declared.call.is_none() {
        return;
    }
    if declared.call.as_ref().is_some_and(|call| call.lists) {
        let dialect = text(answer, "dialect")
            .parse()
            .unwrap_or(SqlDialect::POSTGRES);
        let widths: &[&str] = match values_of_unknown_width(sql, dialect) {
            true => &WIDTHS,
            false => &[],
        };
        if let Some(diagnostics) = answer["diagnostics"].as_array_mut() {
            diagnostics.retain(|d| {
                let rule = &text(d, "rule");
                !COUNTS.contains(rule) && !widths.contains(rule)
            });
        }
    }
    let mut judge = Judge {
        structs: declared.row.as_ref().map_or(&[], |row| &row.structs),
        database: answer["database"].as_str().unwrap_or_default().to_string(),
        found: Vec::new(),
        scanned: Vec::new(),
        at: None,
        constant,
        library: false,
    };
    judge.all(answer, declared, sql);
    let Judge { found, scanned, .. } = judge;
    answer["judged"] = json!(found);
    answer["scanned"] = json!(scanned);
}

impl Judge<'_> {
    fn report(&mut self, rule: &str, message: &str, fix: Option<Value>) {
        let mut found = json!({"rule": rule, "message": message, "fix": fix.map_or_else(Vec::new, |fix| vec![fix])});
        if let Some((found, at)) = found.as_object_mut().zip(self.at) {
            found.insert("at".to_string(), json!(at));
        }
        self.found.push(found);
    }

    fn all(&mut self, answer: &Value, declared: &Declared, sql: &str) {
        let list = |key: &str| answer[key].as_array().into_iter().flatten();
        let query = Read {
            sql,
            dialect: answer["dialect"].as_str().unwrap_or_default(),
            pgx: answer.get("pgx").map(|pgx| pgx["numbered"] == true),
            params: list("params").collect(),
            rejected: list("diagnostics").any(|d| d["rule"] == "rejected-query"),
            known: !(answer["returns_rows"] == true && answer["columns"].is_null()),
        };
        if let Some(call) = &declared.call {
            if !self.call(call, &query, declared) {
                return;
            }
        }
        if !query.known {
            return;
        }
        let columns: Vec<&Value> = list("columns").collect();
        let rows = answer["returns_rows"] == true;
        if let Some(row) = &declared.row {
            match &row.library {
                Some(library) if rows => self.scanned_by(row, library, &columns),
                Some(_) => {}
                None => self.row(row, rows, &columns),
            }
        }
        if let (None, Some(signature), false) =
            (&declared.call, &declared.signature, query.rejected)
        {
            self.params(signature, &query.params);
        }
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
        if starred(columns) {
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
        (self.at, self.library) = (library.at, true);
        self.library_row(row, library, columns);
        (self.at, self.library) = (None, false);
    }

    fn library_row(&mut self, row: &Row, library: &Library, columns: &[&Value]) {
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
        let whole = columns.len() == 1 || row.fields.is_empty();
        if let Some(value) = row.value.as_ref().filter(|_| whole) {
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
        if starred(columns) {
            return;
        }
        let fields = by_name(&row.fields, |f| (f.mapper.column(&f.path), f.also));
        let example = library.mapper.example();
        for column in columns {
            let column_name = text(column, "name");
            let found = self.either(&fields, column_name, |judge, field| {
                if library.judged {
                    judge.field(column, &format!("{name}.{}", field.name), field);
                }
            });
            let sent = library
                .depth
                .is_none_or(|depth| column_name.matches('.').count() < depth);
            if !found && sent {
                self.report(
                    "column-name-mismatch",
                    &format!(
                        "column `{column_name}` has no field in {name}, as {} names fields ({example})",
                        library.name
                    ),
                    None,
                );
            }
        }
    }

    fn either<T>(
        &mut self,
        named: &[HashMap<String, &T>; 2],
        name: &str,
        judge: impl Fn(&mut Self, &T),
    ) -> bool {
        let before = self.found.len();
        let mut first = None;
        for item in named.iter().filter_map(|items| items.get(name)) {
            let judged = self.found.len();
            judge(self, item);
            if self.found.len() == judged {
                self.found.truncate(before);
                return true;
            }
            first.get_or_insert(self.found.len());
        }
        if let Some(first) = first {
            self.found.truncate(first);
        }
        first.is_some()
    }

    fn field(&mut self, column: &Value, name: &str, field: &Field) {
        let column_name = text(column, "name");
        let (spelled, base) = (&field.spelled, &field.base);
        let holds_null =
            field.nullable || self.library && (field.interface || field.custom || base == "[]byte");
        if column["nullable"] == true && !holds_null {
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
        if field.pointer && column["nullable"] == false && !self.constant {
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
        let structs = self.structs;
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
            .and_then(|index| structs.get(index))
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

    fn call(&mut self, call: &Call, query: &Read, declared: &Declared) -> bool {
        let signature = declared.signature.as_ref();
        if query.pgx.is_some() && !matches!(call.bound, Some(Bound::Pgx(_))) && !query.rejected {
            if !call.prepared && !call.spread {
                self.report(
                    "param-count-mismatch",
                    "the query has @name placeholders, which only pgx's NamedArgs bind",
                    None,
                );
            }
            return false;
        }
        let given = call.given.as_deref().zip(signature);
        match &call.bound {
            Some(Bound::Pgx(_) | Bound::SqlNamed { .. }) if query.rejected || !query.known => {}
            Some(Bound::Pgx(pgx)) => {
                self.pgx(pgx, query.pgx == Some(true), &query.params);
                self.fits(
                    pgx.names.as_deref().unwrap_or_default(),
                    given,
                    &query.params,
                );
            }
            Some(Bound::SqlNamed { names }) => self.sql_named(names, given, query),
            Some(source) if self.styled(call, query, true) => {
                self.at = call.at;
                self.fields(call, source, signature, &query.params);
                self.at = None;
            }
            None if signature.is_none() => return self.positional(call, query),
            None if self.styled(call, query, call.named || call.styled) => {
                if let Some((given, signature)) = given {
                    self.arguments(given, signature);
                }
            }
            _ => return false,
        }
        true
    }

    fn styled(&mut self, call: &Call, query: &Read, judged: bool) -> bool {
        if !judged || query.rejected {
            return true;
        }
        let already = self.found.len();
        let binds = self.binds(call, query);
        if binds && call.named && !self.constant && has_double_colon(query.sql) {
            let driver = &call.driver;
            self.report("param-type-mismatch", &format!("{driver} reads :: as an escaped `:`, so the query's :: casts reach the database as `:`: use CAST(x AS type)"), None);
        }
        if call.prepared {
            self.found.truncate(already);
        }
        binds
    }

    fn binds(&mut self, call: &Call, query: &Read) -> bool {
        let named = query.params.iter().any(|p| p["name"].is_string());
        let numbered = query.params.iter().any(|p| !p["name"].is_string());
        if call.named && numbered {
            self.report("param-count-mismatch", "sqlx's Named functions bind :name placeholders, but the query numbers its parameters", None);
            return false;
        }
        if !call.named && named && query.dialect != "sqlite" {
            self.report(
                "param-count-mismatch",
                "the query has :name placeholders, which only sqlx's Named functions bind",
                None,
            );
            return false;
        }
        true
    }

    fn arguments(&mut self, given: &[Given], signature: &Signature) {
        let Some(params) = &signature.params else {
            return;
        };
        let (name, count) = (&signature.name, given.len());
        if count != params.len() {
            self.report(
                "param-count-mismatch",
                &format!("{name} takes {} arguments, {count} given", params.len()),
                None,
            );
            return;
        }
        for (argument, param) in given.iter().zip(params) {
            self.fit(&format!("argument `{}`", param.name), argument, param, name);
        }
    }

    fn fit(&mut self, what: &str, given: &Given, param: &Field, signature: &str) {
        if given.fits.contains(&param.kind) {
            return;
        }
        let (spelled, expected) = (&given.spelled, &param.spelled);
        let around = self.at;
        self.at = given.at.or(around);
        self.report(
            "param-type-mismatch",
            &format!("{what} is {spelled}, but {signature} expects {expected}"),
            None,
        );
        self.at = around;
    }

    fn fits(&mut self, names: &[String], given: Option<(&[Given], &Signature)>, params: &[&Value]) {
        let Some((given, signature)) = given else {
            return;
        };
        let mut indexes: HashMap<&str, usize> = HashMap::new();
        for param in params {
            if let Some((name, index)) = param["name"].as_str().zip(position(param)) {
                indexes.entry(name).or_insert(index);
            }
        }
        for (name, argument) in names.iter().zip(given) {
            let param = indexes
                .get(name.as_str())
                .and_then(|&index| signature.params.as_ref()?.get(index));
            if let Some(param) = param {
                self.fit(&format!("`{name}`"), argument, param, &signature.name);
            }
        }
    }

    fn fields(
        &mut self,
        call: &Call,
        source: &Bound,
        signature: Option<&Signature>,
        params: &[&Value],
    ) {
        let Some(given) = &call.given else {
            return;
        };
        let place = match source {
            Bound::Struct { of, tag, mapper } => format!(
                "the fields of {of}, as sqlx names them (a `{tag}` tag, else {})",
                mapper.of_a_field()
            ),
            Bound::Unfit { of } => {
                let message = match call.prepared {
                    true => format!("a prepared named statement binds one struct or map, not {of}"),
                    false => format!("sqlx binds :name placeholders from a struct, a map or a slice of them, not {of}"),
                };
                self.report("param-type-mismatch", &message, None);
                return;
            }
            _ => "the keys of the map".to_string(),
        };
        let fields = by_name(given, |g| (g.mapper.column(&g.path), g.also));
        for param in params {
            let name = text(param, "name");
            let takes = signature.and_then(|signature| {
                let takes = signature.params.as_ref()?.get(position(param)?)?;
                Some((takes, &signature.name))
            });
            let found = self.either(&fields, name, |judge, argument| {
                if let Some((takes, signature)) = takes {
                    judge.fit(&format!("`:{name}`"), argument, takes, signature);
                }
            });
            if !found {
                self.report(
                    "param-count-mismatch",
                    &format!("`:{name}` is not in {place}"),
                    None,
                );
            }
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
    }

    fn sql_named(&mut self, names: &[String], given: Option<(&[Given], &Signature)>, query: &Read) {
        let params = &query.params;
        match query.dialect.parse() {
            Ok(SqlDialect::MySql(_)) => self.report(
                "param-count-mismatch",
                "go-sql-driver/mysql rejects sql.Named arguments",
                None,
            ),
            Ok(SqlDialect::Sqlite) => {
                let bound: HashSet<&str> = names.iter().map(String::as_str).collect();
                for name in placeholder_names(params)
                    .iter()
                    .filter(|used| !bound.contains(*used))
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
                self.fits(names, given, params);
            }
            Ok(SqlDialect::Postgres(_)) => {
                let call = Call {
                    args: Some(names.len()),
                    ..Call::default()
                };
                self.positional(&call, query);
                let Some((given, signature)) = given else {
                    return;
                };
                let params = signature.params.iter().flatten();
                for ((name, argument), param) in names.iter().zip(given).zip(params) {
                    self.fit(&format!("`{name}`"), argument, param, &signature.name);
                }
            }
            _ => {}
        }
    }

    fn positional(&mut self, call: &Call, query: &Read) -> bool {
        if query.rejected || !query.known {
            return true;
        }
        if !self.styled(call, query, true) {
            return false;
        }
        let params = &query.params;
        let named = params.iter().any(|p| p["name"].is_string());
        let count = params
            .iter()
            .filter_map(|p| position(p))
            .max()
            .map_or(0, |index| index + 1);
        let args = call.args.filter(|_| !call.named && !named);
        if let Some(args) = args.filter(|&args| args != count) {
            self.report(
                "param-count-mismatch",
                &format!("query takes {count} parameters, {args} given"),
                None,
            );
        }
        self.lists(call, query);
        true
    }

    fn lists(&mut self, call: &Call, query: &Read) {
        let given = call.given.as_deref().unwrap_or_default();
        if given.iter().all(|argument| argument.expands.is_none()) {
            return;
        }
        let dialect = query.dialect.parse().unwrap_or(SqlDialect::POSTGRES);
        let holds = expandable_placeholders(query.sql, dialect);
        for (argument, holds) in given.iter().zip(holds) {
            let name = Mapper::Exact.column(&argument.path);
            self.at = argument.at;
            match argument.expands {
                Some(Expands::Pointer) => self.report("param-type-mismatch", &format!("`{name}` is {}, and sqlx.In panics on a pointer to a slice: pass the slice", argument.spelled), None),
                Some(Expands::List) if !holds => self.report("param-count-mismatch", &format!("`{name}` expands to a list, so its `?` must be in a list: write IN (?)"), None),
                _ => {}
            }
            self.at = None;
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

fn by_name<T>(items: &[T], name: impl Fn(&T) -> (String, bool)) -> [HashMap<String, &T>; 2] {
    let mut named = [HashMap::new(), HashMap::new()];
    for item in items {
        let (name, also) = name(item);
        let [configured, default] = &mut named;
        let names = if also { default } else { configured };
        names.entry(name).or_insert(item);
    }
    named
}

fn starred(columns: &[&Value]) -> bool {
    columns.iter().any(|c| c["name"] == "*")
}

fn position(param: &Value) -> Option<usize> {
    let index = param["index"].as_u64()?.checked_sub(1)?;
    usize::try_from(index).ok()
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
