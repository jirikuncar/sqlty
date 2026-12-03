//! The sqlty engine for the browser, as the docs playground runs it.
//!
//! [`run`] reads a JSON request and answers in JSON. Built for `wasm32-unknown-unknown`, the
//! module exports `buffer(len)` (where to write a request of `len` bytes), `run()` (answers
//! it, returning the answer's length) and `output()` (where the answer is). Offsets are
//! UTF-16 code units, as JavaScript strings count them.
//!
//! The target aborts on a panic: `run()` traps, leaving the instance unusable, and `output()`
//! and `output_len()` give the panic's message. The host asks a new instance again, with the
//! message as `crashed`.
//!
//! # Example
//!
//! ```
//! let answer = sqlty_wasm::run(
//!     r#"{"op": "analyze", "source": "q = \"--sql\\nSELECT 1 AS n\"", "dialect": "postgres"}"#,
//! );
//! let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
//! assert_eq!(answer["queries"][0]["row_type"], "tuple[int]");
//! ```

#![cfg_attr(coverage_nightly, feature(coverage_attribute), allow(unused_features))]

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use sqlty_python::breaking::breaking;
use sqlty_python::checker::{query_sites, Diagnostic, SiteKind};
use sqlty_python::config;
use sqlty_python::fixer::fix_module;
use sqlty_python::locate::{self, Queries};
use sqlty_python::migrations::check_schema;
use sqlty_python::options::Options;
use sqlty_python::params::add_param_types;
use sqlty_python::project::{self, FindError, Read};
use sqlty_python::rewriter::{rewrite_source_with, strip_source};
use sqlty_python::rules::RuleConfig;
use sqlty_python::rules::{Rule, Severity};
use sqlty_python::types::symbols::Source;
use sqlty_python::{check, rows};
use sqlty_sql::analyzer::{
    self, duplicate_columns, explain_select, load_schema_with_overrides, load_schema_with_skipped,
    param_conflicts, parse, route, row_type, CandidateKind, Nullability, RuleRef, Schema,
    SchemaData, TypeOverrides,
};
use sqlty_sql::json::{JsonShape, JsonValue};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Op {
    Config,
    Project,
    #[serde(untagged)]
    Source(SourceOp),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum SourceOp {
    Analyze,
    Complete,
    Hover,
    Signature,
    Format,
    Breaking,
    Query,
    Severities,
}

#[derive(Deserialize)]
struct Request {
    op: Op,
    #[serde(default)]
    source: String,
    #[serde(default)]
    sql: Option<String>,
    #[serde(default)]
    values: Vec<Vec<Value>>,
    #[serde(default)]
    schema: String,
    #[serde(default)]
    schema_key: Option<String>,
    #[serde(default)]
    before: String,
    #[serde(default = "postgres")]
    dialect: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    config: String,
    #[serde(default)]
    settings: Option<serde_json::Map<String, Value>>,
    #[serde(default)]
    path: String,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    files: HashMap<String, Option<String>>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    crashed: Option<String>,
    #[serde(default)]
    panic: Option<String>,
}

fn postgres() -> String {
    "postgres".to_string()
}

/// Answer a JSON request about the Python `source`, read against `schema` in `dialect`
/// (`postgres` by default).
///
/// - `analyze`: `diagnostics` (what `sqlty check` reports for a module by itself, each
///   with the `fix` edits of its quick fix), `schema_diagnostics` (what it reports on
///   `schema`, such as `tenant-policy`, offsets into `schema`), `queries` (row type, columns
///   and parameters of each query), `highlights` (the SQL tokens to color), and what
///   `sqlty rewrite`, `sqlty strip` and `sqlty check --fix` make of the source: `rewritten`,
///   `stripped` and `fixed`.
/// - `complete`: the completions at `offset`, and the `range` they replace; `null` outside
///   a query. `complete`, `hover` and `signature` read `sql`, when sent, as the query and
///   `offset` as an offset into it, for a host that finds the query itself.
/// - `hover`: what the word at `offset` is, in Markdown; `null` when nothing.
/// - `signature`: the overloads of the built-in function whose arguments hold `offset`, each
///   with its documentation `url` and the `[start, end]` of each parameter in its `label`,
///   and the active overload and parameter (the count of parameters past the last, which
///   VS Code and Monaco highlight none for); `null` outside a call.
/// - `format`: `formatted`, what `sqlty format` makes of the source. Not part of `analyze`,
///   which runs on every keystroke.
/// - `query`: `columns`, `params` and `diagnostics` of the bare SQL `sql`, for a host in any
///   language; offsets into `sql`. With `schema_key`, `schema` is sent once, not per query.
/// - `severities`: the severity of each rule by name, as `config` sets them, for a host that
///   checks a language itself and reports the engine's rules.
/// - `breaking`: `diagnostics` the source gets against `schema` but not against `before`,
///   as `sqlty breaking` reports what a schema change breaks.
/// - `config`: the sqlty table of `source`, the text of the file at `path`, validated as
///   `sqlty check` validates it, as `{"config": table}`; `null` for a `pyproject.toml` or
///   `Cargo.toml` without one, unless `required`.
/// - `project`: the configuration of the directory `path`, as `sqlty check` finds it from
///   `files`: `{"config": table, "file": path}` with `extend` applied, its `schema` and
///   `queries` relative to the directory of `file`; `null` when no file has one;
///   `{"need": path}` for a file `files` lacks, which the host reads and asks again with;
///   `{"warning": message}` for a `pyproject.toml` or `Cargo.toml` that is not TOML, which
///   `sqlty check` skips. The host passes the table as `settings`.
///
/// A request that `crashed` gets the `internal-error` of `sqlty check` in place of a check.
///
/// `config` is a `sqlty.toml` whose `dialect`, `driver`, `import-style`, `param-types`,
/// `preview`, `max-query-variants`, `rules`, `types`, `deprecated-columns` and `tenancy`
/// apply; another key, or an invalid one, is an `error`, as `sqlty check` reports it.
/// `settings` replaces it with a table `config` answered, `extend` applied.
pub fn run(request: &str) -> String {
    let error = |error: String| json!({ "error": error }).to_string();
    let request: Request = match serde_json::from_str(request) {
        Ok(request) => request,
        Err(found) => return error(found.to_string()),
    };
    let op = match &request.op {
        Op::Source(op) => op,
        Op::Config => return config_answer(&request),
        Op::Project => return project(&request.path, &request.files).to_string(),
    };
    let settings = match request_settings(&request) {
        Ok(settings) => settings,
        Err(found) => return error(found),
    };
    let rules = match RuleConfig::from_overrides(Some(settings.rules)) {
        Ok(rules) => rules,
        Err(found) => return error(found.to_string()),
    };
    let source = request.source.as_str();
    let units = sqlty_python::utf16::Utf16::new(source);
    let utf16 = |byte: usize| units.at(byte);
    if let Some(cause) = &request.crashed {
        return crashed_answer(op, cause, &rules, source, &units);
    }
    if let Some(message) = request.panic {
        #[expect(clippy::panic, reason = "the request asks for it")]
        std::panic::panic_any(message);
    }
    let dialect = settings.dialect.as_deref().unwrap_or(&request.dialect);
    let param_types = settings.param_types;
    let (schema, before) = match load_schemas(&request, &settings.types, dialect, op) {
        Ok(loaded) => loaded,
        Err(answer) => return answer,
    };
    let mut options = match Options::new(
        dialect,
        schema.as_deref(),
        settings.import_style.as_deref(),
        false,
    ) {
        Ok(options) => options,
        Err(found) => return error(found.to_string()),
    };
    let check = |options: &Options<'_>, schema: &Option<Schema>| {
        let has_schema = schema
            .as_ref()
            .is_some_and(|schema| !schema.databases().is_some_and(|all| all.absent));
        checked(
            source,
            dialect,
            options,
            &rules,
            has_schema,
            settings.variants,
        )
    };
    let queries = Queries::new(source, &options.style, &[]);
    let cursor = Cursor::new(&request, &units, &queries, options.schema, dialect);
    let params = |source: String| match param_types {
        true => add_param_types(&source, &options, false),
        false => source,
    };
    let answer = match op {
        SourceOp::Analyze => analyze_json(&Analyzed {
            diagnostics: check(&options, &schema),
            request: &request,
            dialect,
            options: &options,
            schema: &schema,
            queries: &queries,
            rules: &rules,
            params: &params,
            units: &units,
        }),
        SourceOp::Complete => cursor.complete(),
        SourceOp::Hover => cursor.hover(),
        SourceOp::Signature => cursor.signature(),
        SourceOp::Format => {
            json!({ "formatted": sqlty_format::format_source(source, dialect, &options.style) })
        }
        SourceOp::Query => query(cursor.sql, dialect, options.schema, &rules, &request.values),
        SourceOp::Severities => json!({ "severities": Rule::ALL
            .iter()
            .map(|&rule| (rule.name(), rules.severity(rule).as_str()))
            .collect::<HashMap<_, _>>() }),
        SourceOp::Breaking => {
            let against = check(&options, &schema);
            options.schema = before.as_deref();
            let own = check(&options, &before);
            let key = |found: &Diagnostic| (found.line, found.rule.name(), found.message.clone());
            let found = breaking(&own, against, key, |found| found.rule.name());
            json!({ "diagnostics": reported(&found, utf16) })
        }
    };
    answer.to_string()
}

fn request_settings(request: &Request) -> Result<Settings, String> {
    match &request.settings {
        Some(table) => Ok(resolved(&routed(
            table,
            request.base.as_ref(),
            request.file.as_ref(),
        ))),
        None => settings(&request.config),
    }
}

struct Cursor<'a> {
    bare: bool,
    sql: &'a str,
    sql_units: sqlty_python::utf16::Utf16,
    units: &'a sqlty_python::utf16::Utf16,
    offset: usize,
    queries: &'a Queries<'a>,
    dialect: &'a str,
    schema: Option<&'a SchemaData>,
}

impl<'a> Cursor<'a> {
    fn new(
        request: &'a Request,
        units: &'a sqlty_python::utf16::Utf16,
        queries: &'a Queries<'a>,
        schema: Option<&'a SchemaData>,
        dialect: &'a str,
    ) -> Self {
        let bare = request.sql.is_some();
        let sql = request.sql.as_deref().unwrap_or_default();
        Cursor {
            bare,
            sql,
            sql_units: sqlty_python::utf16::Utf16::new(sql),
            units,
            offset: byte_offset(if bare { sql } else { &request.source }, request.offset),
            queries,
            dialect,
            schema,
        }
    }

    fn at(&self, byte: usize) -> usize {
        match self.bare {
            true => self.sql_units.at(byte),
            false => self.units.at(byte),
        }
    }

    fn complete(&self) -> Value {
        let (sql, offset, dialect, schema) = (self.sql, self.offset, self.dialect, self.schema);
        let found = if self.bare {
            Some(analyzer::complete(sql, offset, dialect, schema, 50))
        } else {
            locate::complete(self.queries, offset, dialect, schema, 50)
        };
        found.map_or(Value::Null, |found| {
            completion_json(&found, |byte| self.at(byte))
        })
    }

    fn hover(&self) -> Value {
        let (sql, offset, dialect, schema) = (self.sql, self.offset, self.dialect, self.schema);
        let found = if self.bare {
            analyzer::hover(sql, offset, dialect, schema)
        } else {
            locate::hover(self.queries, offset, dialect, schema)
        };
        found.map_or(Value::Null, |found| {
            json!({
                "start": self.at(found.range.start),
                "end": self.at(found.range.end),
                "contents": found.contents,
            })
        })
    }

    fn signature(&self) -> Value {
        let (sql, offset, dialect, schema) = (self.sql, self.offset, self.dialect, self.schema);
        let found = if self.bare {
            analyzer::signature_help(sql, offset, dialect, schema)
        } else {
            locate::signature_help(self.queries, offset, dialect, schema)
        };
        found.map_or(Value::Null, |found| signature_json(&found))
    }
}

fn config_answer(request: &Request) -> String {
    let path = request.path.as_str();
    let name = path.rsplit('/').next().unwrap_or(path);
    match config::load(request.source.as_bytes(), name, path, request.required) {
        Ok(found) => json!(found.map(|found| json!({ "config": found.table }))).to_string(),
        Err(found) => json!({ "error": found.to_string() }).to_string(),
    }
}

fn crashed_answer(
    op: &SourceOp,
    cause: &str,
    rules: &RuleConfig,
    source: &str,
    units: &sqlty_python::utf16::Utf16,
) -> String {
    let found = check::crashed(cause, rules).diagnostics;
    let found: Vec<_> = found.into_iter().map(|found| found.diagnostic).collect();
    match op {
        SourceOp::Analyze => json!({
            "diagnostics": reported(&found, |byte| units.at(byte)),
            "queries": [],
            "highlights": [],
            "rewritten": source,
            "stripped": source,
            "fixed": source,
        })
        .to_string(),
        _ => json!({ "error": format!(
            "sqlty crashed: {cause}; please report it at {}",
            sqlty_python::report::issue_url(cause)
        ) })
        .to_string(),
    }
}

fn load_schemas(
    request: &Request,
    types: &[(String, String)],
    dialect: &str,
    op: &SourceOp,
) -> Result<(Option<Schema>, Option<Schema>), String> {
    let overrides = match TypeOverrides::new(types, dialect) {
        Ok(overrides) => overrides,
        Err(found) => {
            return Err(json!({ "error": format!("[tool.sqlty.types]: {found}") }).to_string())
        }
    };
    let load = |text: &str, key: Option<&str>| {
        cached(key.unwrap_or(text), dialect, types, || {
            (!text.trim().is_empty()).then(|| match overrides.is_empty() {
                true => load_schema_with_skipped(text, dialect).0,
                false => load_schema_with_overrides(text, dialect, overrides.clone()).0,
            })
        })
    };
    let schema = load(&request.schema, request.schema_key.as_deref());
    if request.schema_key.is_some() && schema.is_none() {
        return Err(json!({ "need": "schema" }).to_string());
    }
    let before = matches!(op, SourceOp::Breaking)
        .then(|| load(&request.before, None))
        .flatten();
    Ok((schema, before))
}

struct Analyzed<'a> {
    diagnostics: Vec<Diagnostic>,
    request: &'a Request,
    dialect: &'a str,
    options: &'a Options<'a>,
    schema: &'a Option<Schema>,
    queries: &'a Queries<'a>,
    rules: &'a RuleConfig,
    params: &'a dyn Fn(String) -> String,
    units: &'a sqlty_python::utf16::Utf16,
}

fn analyze_json(analyzed: &Analyzed<'_>) -> Value {
    let Analyzed {
        diagnostics,
        request,
        dialect,
        options,
        schema,
        queries,
        rules,
        params,
        units,
    } = analyzed;
    let source = request.source.as_str();
    let utf16 = |byte: usize| units.at(byte);
    let schema_units = sqlty_python::utf16::Utf16::new(&request.schema);
    let schema_diagnostics: Vec<Diagnostic> = schema
        .as_deref()
        .map(|loaded| check_schema(loaded, &[(request.schema.as_str(), rules)]))
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    json!({
    "diagnostics": reported(diagnostics, utf16),
    "schema_diagnostics": reported(&schema_diagnostics, |byte| schema_units.at(byte)),
    "queries": query_sites(source, &options.style, &[])
        .into_iter()
        .filter(|(_, kind, _)| *kind == SiteKind::Query)
        .map(|(line, _, sql)| described(line, &sql, dialect, options))
        .collect::<Vec<_>>(),
    "highlights": queries
        .highlights(dialect, schema.as_deref())
        .into_iter()
        .map(|(range, kind)| json!([utf16(range.start), utf16(range.end), kind.token_type(), kind.modifiers()]))
        .collect::<Vec<_>>(),
    "rewritten": params(rewrite_source_with(source, options, false)),
    "stripped": strip_source(source, &options.style),
    "fixed": params(fix_module(source, Source::new(source, VERSION).as_ref(), options, rules, None, None)),
    })
}

fn completion_json(found: &analyzer::Completions, at: impl Fn(usize) -> usize) -> Value {
    json!({
        "start": at(found.replace.start),
        "end": at(found.replace.end),
        "items": found.candidates.iter().map(|candidate| json!({
            "label": candidate.label,
            "kind": candidate_kind(candidate.kind),
            "detail": candidate.detail,
            "sql_type": candidate.sql_type,
            "nullable": candidate.nullable,
        })).collect::<Vec<_>>(),
    })
}

fn signature_json(found: &analyzer::SignatureHelp) -> Value {
    json!({
        "signatures": found.signatures.iter().map(|signature| json!({
            "label": signature.label,
            "url": signature.url(),
            "parameters": signature.parameters.iter().map(|p| [p.label.0, p.label.1]).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "active_signature": found.active_signature,
        "active_parameter": found.active_parameter.unwrap_or(found.signatures[found.active_signature].parameters.len()),
    })
}

struct Settings {
    dialect: Option<String>,
    import_style: Option<String>,
    param_types: bool,
    variants: Option<usize>,
    rules: HashMap<String, String>,
    types: Vec<(String, String)>,
}

fn resolved(table: &serde_json::Map<String, Value>) -> Settings {
    let text = |key: &str| table.get(key).and_then(Value::as_str).map(String::from);
    let pairs = |key: &str| {
        table
            .get(key)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string())))
            .collect::<Vec<_>>()
    };
    let dialect = text("dialect");
    let mut types = match text("driver") {
        Some(driver) => config::driver_types(&driver, dialect.as_deref().unwrap_or("postgres")),
        None => Vec::new(),
    };
    types.extend(pairs("types"));
    let configured = ["deprecated-columns", "tenancy"]
        .into_iter()
        .filter_map(|key| {
            let value = serde_json::from_value::<toml::Value>(table.get(key)?.clone()).ok()?;
            Some((key.to_string(), value))
        });
    types.extend(config::deprecated_types(&toml::Table::from_iter(
        configured,
    )));
    Settings {
        dialect,
        import_style: text("import-style"),
        param_types: table.get("param-types") != Some(&Value::Bool(false)),
        variants: (table.get("preview") == Some(&Value::Bool(true))).then(|| {
            let most = table.get("max-query-variants").and_then(Value::as_u64);
            most.map_or(MAX_QUERY_VARIANTS, |most| {
                usize::try_from(most).unwrap_or(usize::MAX)
            })
        }),
        rules: config::rule_entries(
            table
                .get("rules")
                .and_then(|rules| serde_json::from_value::<toml::Value>(rules.clone()).ok())
                .as_ref(),
        )
        .into_iter()
        .collect(),
        types,
    }
}

const READ: [&str; 10] = [
    "deprecated-columns",
    "dialect",
    "driver",
    "import-style",
    "max-query-variants",
    "param-types",
    "preview",
    "rules",
    "tenancy",
    "types",
];

const MAX_QUERY_VARIANTS: usize = 64;

fn settings(config: &str) -> Result<Settings, String> {
    let table = config::load(config.as_bytes(), "sqlty.toml", "sqlty.toml", true)
        .map_err(|error| error.to_string())?
        .map(|config| config.table)
        .unwrap_or_default();
    if let Some(key) = table.keys().find(|key| !READ.contains(&key.as_str())) {
        return Err(format!(
            "sqlty.toml: the WebAssembly engine reads only {}, not '{key}'",
            READ.join(", ")
        ));
    }
    let table = table
        .into_iter()
        .map(|(key, value)| (key, json!(value)))
        .collect();
    Ok(resolved(&table))
}

const VERSION: (u8, u8) = (3, 14);

#[expect(clippy::too_many_arguments, reason = "split it, never grow it")]
fn checked(
    source: &str,
    dialect: &str,
    options: &Options<'_>,
    rules: &RuleConfig,
    has_schema: bool,
    variants: Option<usize>,
) -> Vec<Diagnostic> {
    let coerce = HashSet::new();
    let settings = rows::Settings {
        options,
        rules,
        index: None,
        module: None,
        coerce: &coerce,
    };
    let pipeline = sqlty_format::pipeline::Pipeline {
        settings: &settings,
        dialect,
        has_schema,
        helpers: None,
        variants,
    };
    let module = Source::new(source, VERSION).map(Arc::new);
    let found = sqlty_format::pipeline::check_module(source, module.as_ref(), &pipeline);
    let found = sqlty_format::pipeline::suppressed(source, module.as_ref(), found, rules);
    let needed = found.needed;
    found
        .diagnostics
        .into_iter()
        .filter(|reported| {
            !reported
                .redundant
                .as_ref()
                .is_some_and(|key| needed.contains(key))
        })
        .map(|reported| reported.diagnostic)
        .collect()
}

fn reported(diagnostics: &[Diagnostic], utf16: impl Fn(usize) -> usize) -> Vec<Value> {
    diagnostics
        .iter()
        .map(|found| {
            let mut reported = json!({
                "rule": found.rule.name(),
                "message": found.message,
                "severity": found.severity.as_str(),
                "line": found.line,
                "start": utf16(found.span.start),
                "end": utf16(found.span.end),
                "fix": found.fix.iter().map(|edit| json!({
                    "start": utf16(edit.range.start),
                    "end": utf16(edit.range.end),
                    "replacement": edit.replacement,
                })).collect::<Vec<_>>(),
            });
            if !found.related.is_empty() {
                reported["related"] = found
                    .related
                    .iter()
                    .map(|related| {
                        json!({
                            "start": utf16(related.span.start),
                            "end": utf16(related.span.end),
                            "message": related.message,
                        })
                    })
                    .collect();
            }
            reported
        })
        .collect()
}

fn described(line: usize, sql: &str, dialect: &str, options: &Options<'_>) -> Value {
    let (routed, schema) = route(sql, dialect, options.schema);
    let parsed = parse(sql, routed);
    let columns = parsed.columns(schema);
    let params = parsed.params(sql, schema).unwrap_or_default();
    let explained = explain_select(sql, dialect, options.schema).unwrap_or_default();
    let rule = |rule: Option<RuleRef>| {
        rule.map(
            |rule| json!({"id": rule.id, "reference": rule.reference, "reasoning": rule.reasoning}),
        )
    };
    json!({
        "line": line,
        "sql": sql,
        "row_type": columns.as_deref().and_then(row_type),
        "columns": columns.iter().flatten().enumerate().map(|(i, column)| json!({
            "name": column.name,
            "type": column.display_type(),
            "sql_type": column.sql_type,
            "type_rule": rule(explained.get(i).and_then(|found| found.type_rule)),
            "nullability_rule": rule(explained.get(i).and_then(|found| found.nullability_rule)),
        })).collect::<Vec<_>>(),
        "params": params.iter().map(|param| json!({
            "index": param.index,
            "name": param.name,
            "type": param.python_type,
            "sql_type": param.sql_type,
            "nullable": match param.nullability {
                Nullability::Nullable => Some(true),
                Nullability::NonNull => Some(false),
                Nullability::Unknown => None,
            },
        })).collect::<Vec<_>>(),
    })
}

type SchemaKey = (String, String, Vec<(String, String)>);

thread_local! {
    static SCHEMAS: std::cell::RefCell<Vec<(SchemaKey, Schema)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn cached(
    key: &str,
    dialect: &str,
    types: &[(String, String)],
    load: impl FnOnce() -> Option<Schema>,
) -> Option<Schema> {
    SCHEMAS.with_borrow_mut(|schemas| {
        let hit = schemas
            .iter()
            .position(|((k, d, o), _)| k == key && d == dialect && o == types);
        let entry = match hit {
            Some(at) => schemas.remove(at),
            None => (
                (key.to_string(), dialect.to_string(), types.to_vec()),
                load()?,
            ),
        };
        let schema = Arc::clone(&entry.1);
        schemas.insert(0, entry);
        schemas.truncate(2);
        Some(schema)
    })
}

/// The answer of `query`: what one parse of `sql` tells, as `check` reports it, offsets in
/// UTF-16 code units. The Go binding (`sqlty-ffi`) answers the same. `values` holds, per
/// placeholder, what a host may send for it: `{"text": ...}` as the server reads it, or
/// `{"null": true}`; the first one the parameter rejects is a `param-type-mismatch`
/// diagnostic that names its placeholder as `param`.
pub fn query(
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
    rules: &RuleConfig,
    values: &[Vec<Value>],
) -> Value {
    let units = sqlty_python::utf16::Utf16::new(sql);
    let (routed, schema) = route(sql, dialect, schema);
    let parsed = parse(sql, routed);
    let nullable = |nullability: Nullability| match nullability {
        Nullability::Nullable => Some(true),
        Nullability::NonNull => Some(false),
        Nullability::Unknown => None,
    };
    let diagnostic = |rule: Rule, message: String, span: Range<usize>, fix: Option<String>| {
        let severity = rules.severity(rule);
        (severity != Severity::Ignore).then(|| {
            let (start, end) = (units.at(span.start), units.at(span.end));
            json!({
                "rule": rule.name(),
                "message": message,
                "severity": severity.as_str(),
                "start": start,
                "end": end,
                "fix": fix.map(|replacement| json!({"start": start, "end": end, "replacement": replacement})).into_iter().collect::<Vec<_>>(),
            })
        })
    };
    if let Some(error) = parsed.error() {
        let found = diagnostic(
            Rule::UnparsedQuery,
            format!("query does not parse: {error}"),
            0..sql.len(),
            None,
        );
        return json!({"returns_rows": true, "columns": null, "params": [], "diagnostics": found.into_iter().collect::<Vec<_>>()});
    }
    let (columns, mut found) = parsed.analyze_with_diagnostics(schema);
    let params = parsed.params(sql, schema).unwrap_or_default();
    found.extend(param_conflicts(&params));
    let mut diagnostics: Vec<Value> = found
        .into_iter()
        .filter(|found| !found.shadowed_by.is_some_and(|rule| rules.is_enabled(rule)))
        .filter_map(|found| {
            let span = found.span.unwrap_or(0..sql.len());
            diagnostic(found.rule, found.message, span, found.replacement)
        })
        .collect();
    let postgres = routed.parse() == Ok(analyzer::SqlDialect::Postgres);
    for (param, sent) in params.iter().zip(values) {
        if let Some(message) = sent
            .iter()
            .find_map(|value| rejected_value(param, value, postgres))
        {
            let label = format!("parameter {}", param.index);
            if let Some(mut found) = diagnostic(
                Rule::ParamTypeMismatch,
                format!("{label} {message}"),
                0..sql.len(),
                None,
            ) {
                found["param"] = json!(param.index);
                diagnostics.push(found);
            }
        }
    }
    if let Some(columns) = &columns {
        let names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
        diagnostics.extend(
            duplicate_columns(&names, sql, routed, schema)
                .into_iter()
                .filter_map(|message| {
                    diagnostic(Rule::DuplicateColumn, message, 0..sql.len(), None)
                }),
        );
    }
    json!({
        "returns_rows": parsed.returns_rows(),
        "columns": columns.map(|columns| columns.iter().map(|column| json!({
            "name": column.name,
            "sql_type": column.sql_type.as_deref().or_else(|| constant_sql_type(column.python_type.as_deref()?)),
            "python_type": column.python_type,
            "nullable": nullable(column.nullability),
            "json": column.json.as_ref().filter(|shape| **shape != JsonShape::Any).map(json_shape),
        })).collect::<Vec<_>>()),
        "params": params.iter().map(|param| json!({
            "index": param.index,
            "name": param.name,
            "sql_type": param.sql_type,
            "nullable": nullable(param.nullability),
        })).collect::<Vec<_>>(),
        "diagnostics": diagnostics,
    })
}

fn rejected_value(param: &analyzer::Param, value: &Value, postgres: bool) -> Option<String> {
    if value["null"] == true {
        return (param.nullability == Nullability::NonNull)
            .then(|| "is not nullable, got null".to_string());
    }
    let text = value["text"].as_str().filter(|_| postgres && !param.cast)?;
    let sql_type = param.sql_type.as_deref().unwrap_or_default();
    let spelled = || sqlty_python::unparse::repr_str(text);
    if matches!(sql_type, "JSON" | "JSONB") {
        return serde_json::from_str::<serde::de::IgnoredAny>(text)
            .is_err()
            .then(|| format!("is {}, which is not valid JSON", spelled()));
    }
    let literal = text.trim_start();
    if sql_type.starts_with("ARRAY<")
        && !(literal.starts_with('{') || literal.starts_with('[') && literal.contains("]={"))
    {
        return Some(format!("is {}, which is no array literal", spelled()));
    }
    check::rejected_text(param, text)
}

fn json_shape(shape: &JsonShape) -> Value {
    let value =
        |value: &JsonValue| json!({"shape": json_shape(&value.shape), "nullable": value.nullable});
    match shape {
        JsonShape::Any | JsonShape::Never => json!("any"),
        JsonShape::Null => json!("null"),
        JsonShape::Boolean => json!("boolean"),
        JsonShape::Integer | JsonShape::Number => json!("number"),
        JsonShape::String => json!("string"),
        JsonShape::Array(item) => json!({"array": value(item)}),
        JsonShape::Map(item) => json!({"map": value(item)}),
        JsonShape::Object(fields) => json!({"object": fields.iter().map(|field| json!({
            "name": field.name,
            "value": value(&field.value),
            "optional": field.optional,
        })).collect::<Vec<_>>()}),
    }
}

fn constant_sql_type(python_type: &str) -> Option<&'static str> {
    let base = match python_type.strip_prefix("typing.Literal[") {
        Some(values) if values.starts_with(['\'', '"']) => "str",
        Some(_) => "int",
        None => python_type,
    };
    const TYPES: [(&str, &str); 5] = [
        ("int", "INT"),
        ("str", "TEXT"),
        ("bool", "BOOLEAN"),
        ("float", "DOUBLE"),
        ("decimal.Decimal", "DECIMAL"),
    ];
    TYPES
        .iter()
        .find(|(python, _)| *python == base)
        .map(|(_, sql)| *sql)
}

fn byte_offset(source: &str, units: usize) -> usize {
    let mut counted = 0;
    for (byte, char) in source.char_indices() {
        if counted >= units {
            return byte;
        }
        counted += char.len_utf16();
    }
    source.len()
}

fn candidate_kind(kind: CandidateKind) -> &'static str {
    match kind {
        CandidateKind::Table => "table",
        CandidateKind::View => "view",
        CandidateKind::Cte => "cte",
        CandidateKind::Column => "column",
        CandidateKind::Join => "join",
        CandidateKind::Function => "function",
        CandidateKind::Keyword => "keyword",
        CandidateKind::Result => "result",
        CandidateKind::Value => "value",
    }
}

#[cfg(target_arch = "wasm32")]
mod abi {
    use std::cell::RefCell;
    use std::sync::Once;

    thread_local! {
        static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        static OUTPUT: RefCell<String> = const { RefCell::new(String::new()) };
    }

    #[no_mangle]
    extern "C" fn buffer(len: usize) -> *mut u8 {
        INPUT.with_borrow_mut(|input| {
            input.clear();
            input.resize(len, 0);
            input.as_mut_ptr()
        })
    }

    static HOOK: Once = Once::new();

    #[no_mangle]
    extern "C" fn run() -> usize {
        HOOK.call_once(|| {
            std::panic::set_hook(Box::new(|info| {
                let cause = info.payload_as_str().unwrap_or("unknown cause");
                OUTPUT.with(|output| {
                    if let Ok(mut output) = output.try_borrow_mut() {
                        *output = cause.to_string();
                    }
                });
            }));
        });
        OUTPUT.with_borrow_mut(String::clear);
        let answer = INPUT.with_borrow(|input| match std::str::from_utf8(input) {
            Ok(request) => super::run(request),
            Err(error) => serde_json::json!({ "error": error.to_string() }).to_string(),
        });
        OUTPUT.with_borrow_mut(|output| {
            *output = answer;
            output.len()
        })
    }

    #[no_mangle]
    extern "C" fn output() -> *const u8 {
        OUTPUT.with_borrow(|output| output.as_ptr())
    }

    #[no_mangle]
    extern "C" fn output_len() -> usize {
        OUTPUT.with_borrow(String::len)
    }
}

fn routed(
    table: &serde_json::Map<String, Value>,
    base: Option<&String>,
    file: Option<&String>,
) -> serde_json::Map<String, Value> {
    let (Some(base), Some(file)) = (base, file) else {
        return table.clone();
    };
    let Ok(project) = serde_json::from_value::<toml::Table>(Value::Object(table.clone())) else {
        return table.clone();
    };
    let missing = |_: &Path| Read::Missing;
    let found = project::route(&project, Path::new(base), Path::new(file), &missing);
    json!(project::file_table(&project, &found))
        .as_object()
        .cloned()
        .unwrap_or_default()
}

fn project(directory: &str, files: &HashMap<String, Option<String>>) -> Value {
    let read = |path: &Path| match path.to_str().and_then(|path| files.get(path)) {
        Some(Some(text)) => Read::Text(text.as_bytes().to_vec()),
        Some(None) => Read::Missing,
        None => Read::Unread,
    };
    match project::find(Path::new(directory), &read) {
        Ok(Some(found)) => json!({ "config": found.config.table, "file": found.file }),
        Ok(None) => Value::Null,
        Err(FindError::Need(path)) => json!({ "need": path }),
        Err(FindError::Syntax(message)) => json!({ "warning": message }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}
