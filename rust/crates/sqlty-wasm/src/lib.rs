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
use std::str::FromStr;
use std::sync::Arc;

use lsp_types::{CompletionList, PositionEncodingKind, Uri};

use serde::Deserialize;
use serde_json::{json, Value};
use sqlty_lsp::editor::LineIndex;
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
    param_conflicts, parse, route, row_type, Databases, Nullability, RuleRef, Schema, SchemaData,
    TypeOverrides, Versions, DEFAULT,
};
use sqlty_sql::json::{JsonShape, JsonValue};
use sqlty_sql::migrations::up_sections;
pub use typescript::TypeScript;

pub mod declared;
mod go;
mod kind;
mod template;
mod typescript;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Op {
    Config,
    Project,
    Schema,
    Legend,
    Compose,
    Drivers,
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
    Definition,
    Tokens,
    Diagnostics,
    Suppress,
}

#[derive(Deserialize)]
struct Request {
    op: Op,
    #[serde(default)]
    source: String,
    #[serde(default)]
    sql: Option<String>,
    #[serde(default, deserialize_with = "schema_text")]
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
    entries: Vec<String>,
    #[serde(default)]
    listings: HashMap<String, Option<Vec<(String, bool)>>>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    crashed: Option<String>,
    #[serde(default)]
    panic: Option<String>,
    #[serde(default = "untitled")]
    uri: String,
    #[serde(default = "schema_files")]
    schema_files: Vec<(String, usize)>,
    #[serde(default)]
    diagnostics: Vec<sqlty_lsp::editor::Diagnostic>,
    #[serde(default)]
    template: Option<template::Template>,
    #[serde(default)]
    at: Option<usize>,
    #[serde(default)]
    ranges: Vec<(usize, usize)>,
    #[serde(default)]
    comments: Vec<(usize, String)>,
    #[serde(default)]
    found: Vec<(usize, String)>,
    #[serde(flatten)]
    asked: Asked,
    #[serde(flatten)]
    declared: declared::Declared,
}

/// What a host asks of `query` besides the analysis of its SQL.
#[derive(Default, Deserialize)]
pub struct Asked {
    /// The TypeScript types to give columns and parameters.
    #[serde(default)]
    pub typescript: Option<TypeScript>,
    /// Per placeholder, the values a host may send for it.
    #[serde(default)]
    pub values: Vec<Vec<Value>>,
    /// The language the host checks; TypeScript when `typescript` is set, else Python.
    #[serde(default)]
    pub language: Option<Language>,
    /// The project's `types` entries; with Go, each column and parameter answers as
    /// `configured` the entry its type comes from, else `null`.
    #[serde(skip)]
    pub overrides: Option<TypeOverrides>,
}

/// A language a host checks queries in, which names the types messages speak of.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// `sqlty check` and the language server.
    Python,
    /// The ESLint plugin.
    TypeScript,
    /// `sqlty-vet`.
    Go,
}

impl Language {
    fn types(self) -> &'static str {
        match self {
            Language::Python => sqlty_sql::diagnostics::NO_HOST_TYPE,
            Language::TypeScript => "TypeScript type",
            Language::Go => "Go type",
        }
    }
}

fn composed(request: &Request) -> Value {
    let Some(template) = &request.template else {
        return json!({ "error": "compose needs a template" });
    };
    let composed = template.compose(&request.dialect);
    json!({
        "sql": composed.sql,
        "at": request.at.and_then(|at| composed.at(at)),
        "ranges": request.ranges.iter().map(|&(start, end)| composed.range(start, end)).collect::<Vec<_>>(),
    })
}

fn untitled() -> String {
    "untitled:source".to_string()
}

#[derive(Deserialize)]
#[serde(untagged, expecting = "`schema` must be a string or a list of strings")]
enum SchemaText {
    One(String),
    Files(Vec<String>),
}

fn schema_text<'de, D: serde::Deserializer<'de>>(schema: D) -> Result<String, D::Error> {
    Ok(match SchemaText::deserialize(schema)? {
        SchemaText::One(text) => text,
        SchemaText::Files(files) => {
            let up: Vec<_> = files.iter().map(|file| up_sections(file)).collect();
            up.join(";\n")
        }
    })
}

fn schema_files() -> Vec<(String, usize)> {
    vec![("untitled:schema.sql".to_string(), 0)]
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
///   and parameters of each query), and what `sqlty rewrite`, `sqlty strip` and
///   `sqlty check --fix` make of the source: `rewritten`, `stripped` and `fixed`.
/// - `format`: `formatted`, what `sqlty format` makes of the source. Not part of `analyze`,
///   which runs on every keystroke.
/// - `query`: `columns`, `params` and `diagnostics` of the bare SQL `sql`, for a host in any
///   language; offsets into `sql`. With `schema_key`, `schema` is sent once, not per query.
///   With `typescript` (`driver`, `pg` or `postgres` for PostgreSQL, `mysql2` for MySQL,
///   `better-sqlite3` for SQLite, the dialect's by default, and `types`, TypeScript types by
///   `table.column` or SQL type), each column and parameter has the TypeScript `type` of its
///   value; for `python`, its Python `type`. `language` (`python`, `typescript` or `go`; `typescript` when `typescript` is
///   set, else `python`) names the types `unknown-type` says are missing. For `go`, each
///   column has `types` (the Go types its driver reads it into, best first),
///   `type` (the type a field reading it is declared as) and the `fields` of a composite
///   type; each parameter `types` (the types its driver binds) and `placeholder` (how
///   messages name it); each of both `configured`, the `types` entry of the configuration its
///   type comes from; and the answer `database`, the name of the dialect's database.
///   With `template` (a tagged template: `quasis` and `expressions` with the `members` their
///   values may be, or `variants` of them when fragments are spliced in, `type_arguments`,
///   `tag`, the ESLint `target` and `enforce`), the SQL of each variant is composed, what its
///   driver sends is judged, and the answer has the first variant's `sql`, the row `type` the
///   variants agree on and their `problems` in source offsets, each with `fix` edits that
///   carry a `title` and `autofix` when the first edit is applied without asking.
/// - `compose`: the `sql` of `template`, the offset into it of the source offset `at`, and the
///   source range of each of `ranges` in it, for editor features in a tagged template.
/// - `severities`: the severity of each rule by name, as `config` sets them, for a host that
///   checks a language itself and reports the engine's rules.
/// - `suppress`: what the `// sqlty: ignore` `comments` of a Go file, each `[line, text]`,
///   leave of the `found` findings of such a host, each `[line, rule]`, as [`suppress`]
///   answers it.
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
/// - `schema`: the `files` the `schema` `entries` of a table name, as `sqlty check` reads
///   them (a file, every `.sql` under a directory, or a glob), relative to the directory
///   `path`, in order and each once; `{"need": path}` for a directory `listings` lacks
///   (each `[name, is_directory]`, `null` for none), which the host lists and asks again
///   with. With `file`, the table
///   is the one that file reads, its database's keys and its overrides' rules applied.
///
/// The editor ops answer as `sqlty server` does, in Language Server Protocol JSON with
/// UTF-16 positions in the source, or in `sql` when sent: `complete`, `hover`, `signature`
/// and `definition` read `offset`, and answer `null` outside a query; `sql`, when sent, is
/// the query of a host that finds it itself, `offset` an offset into it.
///
/// - `complete`: a `CompletionList`, each item resolved.
/// - `hover`: a `Hover`.
/// - `signature`: a `SignatureHelp`.
/// - `definition`: a `Location` in `uri` or in one of the `schema_files` (each `[uri,
///   start]`, the UTF-16 offset in `schema` it starts at).
/// - `tokens`: the `SemanticTokens` of the source, counted in the `legend`.
/// - `diagnostics`: the `diagnostics` sent, as `analyze` or `query` reports them with
///   UTF-16 offsets into the source, as `Diagnostic`s of `uri`, and the quick fix of each
///   (`null` for none) as `actions`.
/// - `legend`: the `SemanticTokensLegend` of `tokens`.
/// - `drivers`: the Go driver definitions, as `sqlty_drivers::go_json` spells them.
///
/// A request that `crashed` gets the `internal-error` of `sqlty check` in place of a check.
///
/// `config` is a `sqlty.toml` whose `dialect`, `version`, `driver`, `import-style`,
/// `param-types`, `preview`, `max-query-variants`, `rules`, `types`, `deprecated-columns` and
/// `tenancy` apply; another key, or an invalid one, is an `error`, as `sqlty check` reports it.
/// `settings` replaces it with a table `config` answered, `extend` applied.
pub fn run(request: &str) -> String {
    let error = |error: String| json!({ "error": error }).to_string();
    let mut request: Request = match jiter::serde::from_str(request) {
        Ok(request) => request,
        Err(found) => return error(found.to_string()),
    };
    let op = match request.op {
        Op::Source(op) => op,
        Op::Config => {
            let path = request.path.as_str();
            let name = path.rsplit('/').next().unwrap_or(path);
            return match config::load(request.source.as_bytes(), name, path, request.required) {
                Ok(found) => json!(found.map(|found| json!({ "config": found.table }))).to_string(),
                Err(found) => error(found.to_string()),
            };
        }
        Op::Project => return project(&request).to_string(),
        Op::Schema => return schema(&request).to_string(),
        Op::Legend => return json!(sqlty_lsp::editor::legend()).to_string(),
        Op::Compose => return composed(&request).to_string(),
        Op::Drivers => return sqlty_drivers::go_json().to_string(),
    };
    let settings = match &request.settings {
        Some(table) => Ok(resolved(table)),
        None => settings(&request.config),
    };
    let mut settings = match settings {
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
        let found = check::crashed(cause, &rules).diagnostics;
        let found: Vec<_> = found.into_iter().map(|found| found.diagnostic).collect();
        return match op {
            SourceOp::Analyze => json!({
                "diagnostics": reported(&found, utf16),
                "queries": [],
                "rewritten": source,
                "stripped": source,
                "fixed": source,
            })
            .to_string(),
            _ => error(format!(
                "sqlty crashed: {cause}; please report it at {}",
                sqlty_python::report::issue_url(cause)
            )),
        };
    }
    if let Some(message) = request.panic {
        #[expect(clippy::panic, reason = "the request asks for it")]
        std::panic::panic_any(message);
    }
    settings.types.extend(
        request
            .asked
            .typescript
            .iter()
            .flat_map(TypeScript::columns),
    );
    let dialect = settings.dialect.as_deref().unwrap_or(&request.dialect);
    let param_types = settings.param_types;
    let overrides = match TypeOverrides::new(&settings.types, dialect) {
        Ok(overrides) => overrides,
        Err(found) => return error(format!("[tool.sqlty.types]: {found}")),
    };
    if request.asked.language == Some(Language::Go) {
        request.asked.overrides = Some(overrides.clone());
    }
    let load = |text: &str, key: Option<&str>| {
        cached(key.unwrap_or(text), dialect, &settings.types, || {
            let text = &up_sections(text);
            (!text.trim().is_empty()).then(|| match overrides.is_empty() {
                true => load_schema_with_skipped(text, dialect).0,
                false => load_schema_with_overrides(text, dialect, overrides.clone()).0,
            })
        })
    };
    let schema = load(&request.schema, request.schema_key.as_deref());
    if request.schema_key.is_some() && schema.is_none() {
        return json!({ "need": "schema" }).to_string();
    }
    let schema = match settings.version {
        Some(versions) => Some(versioned(schema, dialect, versions)),
        None => schema,
    };
    let before = matches!(op, SourceOp::Breaking)
        .then(|| load(&request.before, None))
        .flatten();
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
    let bare = request.sql.is_some();
    let sql = request.sql.as_deref().unwrap_or_default();
    let text = if bare { sql } else { source };
    let index = LineIndex::new(text, &PositionEncodingKind::UTF16);
    let text_units = sqlty_python::utf16::Utf16::new(text);
    let byte = |at: usize| text_units.byte(at).min(text.len());
    let offset = byte(request.offset);
    let Ok(uri) = Uri::from_str(&request.uri) else {
        return error(format!("not a URI: {}", request.uri));
    };
    let queries = Queries::new(source, &options.style, &[]);
    let params = |source: String| match param_types {
        true => add_param_types(&source, &options, false),
        false => source,
    };
    let answer = match op {
        SourceOp::Analyze => {
            let diagnostics = check(&options, &schema);
            let schema_units = sqlty_python::utf16::Utf16::new(&request.schema);
            let schema_diagnostics: Vec<Diagnostic> = schema
                .as_deref()
                .map(|loaded| check_schema(loaded, &[(request.schema.as_str(), &rules)]))
                .into_iter()
                .flatten()
                .flatten()
                .collect();
            json!({
            "diagnostics": reported(&diagnostics, utf16),
            "schema_diagnostics": reported(&schema_diagnostics, |byte| schema_units.at(byte)),
            "queries": query_sites(source, &options.style, &[])
                .into_iter()
                .filter(|(_, kind, _)| *kind == SiteKind::Query)
                .map(|(line, _, sql)| described(line, &sql, dialect, &options))
                .collect::<Vec<_>>(),
            "rewritten": params(rewrite_source_with(source, &options, false)),
            "stripped": strip_source(source, &options.style),
            "fixed": params(fix_module(source, Source::new(source, VERSION).as_ref(), &options, &rules, None, None)),
            })
        }
        SourceOp::Complete => match if bare {
            Some(analyzer::complete(sql, offset, dialect, options.schema, 50))
        } else {
            locate::complete(&queries, offset, dialect, options.schema, 50)
        } {
            Some(found) => completed(sqlty_lsp::editor::completion(found, &index, false)),
            None => Value::Null,
        },
        SourceOp::Hover => json!(if bare {
            analyzer::hover(sql, offset, dialect, options.schema)
        } else {
            locate::hover(&queries, offset, dialect, options.schema)
        }
        .map(|found| sqlty_lsp::editor::hover(found, &index))),
        SourceOp::Signature => json!(if bare {
            analyzer::signature_help(sql, offset, dialect, options.schema)
        } else {
            locate::signature_help(&queries, offset, dialect, options.schema)
        }
        .map(|found| sqlty_lsp::editor::signature_help(&found))),
        SourceOp::Definition => {
            let schema_sql = Some(request.schema.as_str()).filter(|sql| !sql.is_empty());
            let found = if bare {
                analyzer::definition(sql, offset, dialect, options.schema, schema_sql)
            } else {
                locate::definition(&queries, offset, dialect, options.schema, schema_sql)
            };
            let schema_units = sqlty_python::utf16::Utf16::new(&request.schema);
            let files: Vec<_> = request
                .schema_files
                .iter()
                .map(|(file, start)| (file, schema_units.byte(*start)))
                .collect();
            json!(found.and_then(|found| sqlty_lsp::editor::location(
                found,
                &uri,
                &index,
                schema_sql.map(|sql| (sql, files.as_slice())),
                |file| Uri::from_str(file).ok(),
                &PositionEncodingKind::UTF16,
            )))
        }
        SourceOp::Tokens => json!(sqlty_lsp::editor::tokens(
            queries.highlights(dialect, schema.as_deref()),
            &LineIndex::new(source, &PositionEncodingKind::UTF16)
        )),
        SourceOp::Diagnostics => {
            let found: Vec<_> = request
                .diagnostics
                .into_iter()
                .map(|mut found| {
                    (found.start, found.end) = (byte(found.start), byte(found.end));
                    for edit in &mut found.fix {
                        (edit.start, edit.end) = (byte(edit.start), byte(edit.end));
                    }
                    for related in &mut found.related {
                        (related.start, related.end) = (byte(related.start), byte(related.end));
                    }
                    found
                })
                .collect();
            json!({
                "diagnostics": found.iter().map(|found| sqlty_lsp::editor::diagnostic(found, &uri, &index)).collect::<Vec<_>>(),
                "actions": found.iter().map(|found| sqlty_lsp::editor::quick_fix(found, &uri, None, &index)).collect::<Vec<_>>(),
            })
        }
        SourceOp::Format => {
            json!({ "formatted": sqlty_format::format_source(source, dialect, &options.style, None) })
        }
        SourceOp::Query => match &request.template {
            None => {
                let mut answer =
                    declared::ask(&request.declared, sql, dialect, options.schema, |sql| {
                        query(sql, dialect, options.schema, &rules, &request.asked)
                    });
                let schema = options
                    .schema
                    .is_some_and(|schema| !schema.databases().is_some_and(|all| all.absent));
                declared::judge(&mut answer, &request.declared, schema, sql);
                answer
            }
            Some(template) => {
                let asked = &request.asked;
                let driver = match asked.typescript.as_ref() {
                    Some(ts) => ts.for_dialect(dialect).map(|types| types.driver()),
                    None => typescript::driver_of(dialect),
                };
                let driver = match driver {
                    Ok(driver) => driver,
                    Err(found) => return error(found),
                };
                let ask = |sql: &str, values| {
                    let asked = Asked {
                        typescript: asked.typescript.clone(),
                        values,
                        language: asked.language,
                        overrides: None,
                    };
                    query(sql, dialect, options.schema, &rules, &asked)
                };
                let arms = |sql: &str| arm_types(sql, dialect, options.schema, asked);
                template.check(dialect, driver, &rules, ask, arms)
            }
        },
        SourceOp::Severities => json!({ "severities": Rule::ALL
            .iter()
            .map(|&rule| (rule.name(), rules.severity(rule).as_str()))
            .collect::<HashMap<_, _>>() }),
        SourceOp::Suppress => suppress(&request.comments, &request.found, &rules),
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

fn borrowed(all: &[(usize, String)]) -> Vec<(usize, &str)> {
    all.iter()
        .map(|(line, text)| (*line, text.as_str()))
        .collect()
}

/// The `suppress` answer: of `found`, each `(line, rule name)`, the indexes of those the
/// `comments` of a Go file (each `(line, text)`) leave `kept`, and an `unused` entry, with the
/// index of its `comment`, for each comment or rule of one that suppresses nothing.
pub fn suppress(
    comments: &[(usize, String)],
    found: &[(usize, String)],
    rules: &RuleConfig,
) -> Value {
    let (kept, unused) =
        sqlty_python::suppress::apply_go(&borrowed(comments), &borrowed(found), rules);
    let unused: Vec<Value> = unused
        .iter()
        .map(|found| json!({ "comment": found.span.start, "message": found.message }))
        .collect();
    json!({ "kept": kept, "unused": unused })
}

struct Settings {
    dialect: Option<String>,
    version: Option<Versions>,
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
        version: text("version").and_then(|spec| spec.parse().ok()),
        import_style: text("import-style"),
        param_types: table.get("param-types") != Some(&Value::Bool(false)),
        variants: (table.get("preview") != Some(&Value::Bool(false))).then(|| {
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

const READ: [&str; 11] = [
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
    "version",
];

const MAX_QUERY_VARIANTS: usize = 64;

fn versioned(schema: Option<Schema>, dialect: &str, versions: Versions) -> Schema {
    let absent = schema.is_none();
    let schema = schema.unwrap_or_else(|| load_schema_with_skipped("", dialect).0);
    let databases = Databases {
        name: DEFAULT.to_string(),
        absent,
        others: Vec::new(),
        versions: vec![(DEFAULT.to_string(), versions)],
    };
    SchemaData::with_databases(&schema, databases)
}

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
        project: None,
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
    let analysis = parsed.analyze_with_params(sql, schema);
    let columns = analysis.columns;
    let params = analysis.params.unwrap_or_default();
    let explained = explain_select(sql, dialect, options.schema).unwrap_or_default();
    let rule = |rule: Option<RuleRef>| {
        rule.map(
            |rule| json!({"id": rule.id, "reference": rule.reference, "docs": rule.docs(), "reasoning": rule.reasoning}),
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
        let schema = entry.1.clone();
        schemas.insert(0, entry);
        schemas.truncate(2);
        Some(schema)
    })
}

/// The answer of `query`: what one parse of `sql` tells, as `check` reports it, offsets in
/// UTF-16 code units, and `dialect`, the canonical name of the dialect it is read in (its
/// database's when its first line names one). The Go binding (`sqlty-ffi`) answers the same. `asked` may hold, per
/// placeholder in `values`, what a host may send for it: `{"text": ...}` as the server reads it, or
/// `{"null": true}`; the first one the parameter rejects is a `param-type-mismatch`
/// diagnostic that names its placeholder as `param`.
pub fn query(
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
    rules: &RuleConfig,
    asked: &Asked,
) -> Value {
    let typescript = match asked.typescript.as_ref().map(|ts| ts.for_dialect(dialect)) {
        Some(Err(error)) => return json!({ "error": error }),
        found => found.and_then(Result::ok),
    };
    let values = &asked.values;
    let language = asked.language.unwrap_or(match typescript {
        Some(_) => Language::TypeScript,
        None => Language::Python,
    });
    let units = sqlty_python::utf16::Utf16::new(sql);
    let full = schema;
    let (routed, schema) = route(sql, dialect, schema);
    let known = routed.parse::<analyzer::SqlDialect>().ok();
    let named = known.map_or(routed, |dialect| dialect.name());
    let parsed = parse(sql, routed);
    let nullable = |nullability: Nullability| match nullability {
        Nullability::Nullable => Some(true),
        Nullability::NonNull => Some(false),
        Nullability::Unknown => None,
    };
    let diagnostic = |rule: Rule, message: String, span: Range<usize>, fix: Option<String>| {
        let severity = rules.severity(rule);
        (severity != Severity::Ignore).then(|| {
            let message = match message.strip_suffix(sqlty_sql::diagnostics::NO_HOST_TYPE) {
                Some(head) if rule == Rule::UnknownType => format!("{head}{}", language.types()),
                _ => message,
            };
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
        return json!({"returns_rows": true, "columns": null, "params": [], "diagnostics": found.into_iter().collect::<Vec<_>>(), "dialect": named});
    }
    let analysis = parsed.analyze_with_params(sql, schema);
    let (columns, mut found) = (analysis.columns, analysis.diagnostics);
    let params = analysis.params.unwrap_or_default();
    found.extend(param_conflicts(&params));
    found.extend(parsed.version_gaps(analyzer::database_name(sql), full));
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
    let mut answer = json!({
        "returns_rows": parsed.returns_rows(),
        "columns": columns.map(|columns| columns.iter().map(|column| {
            let sql_type = column.sql_type.as_deref().or_else(|| constant_sql_type(column.python_type.as_deref()?));
            let python = column.python_type.as_deref();
            let mut found = json!({
                "name": column.name,
                "sql_type": sql_type,
                "nullable": nullable(column.nullability),
                "json": column.json.as_ref().filter(|shape| **shape != JsonShape::Any).map(json_shape),
            });
            if let Some(typescript) = &typescript {
                found["type"] = json!(typescript.column(column, sql_type));
            } else if language == Language::Python {
                found["type"] = json!(python.filter(|python| !python.starts_with(typescript::COLUMN)));
            }
            if language == Language::Go {
                go_column(&mut found, known, sql_type, python, column.nullability == Nullability::Nullable);
                found["configured"] = json!(asked.overrides.as_ref().and_then(|types| types.configured(sql_type, python)));
                if let Some(fields) = sql_type.and_then(|sql_type| composite_fields(sql_type, named, known, schema?, 0)) {
                    found["fields"] = fields;
                }
            }
            found
        }).collect::<Vec<_>>()),
        "params": params.iter().map(|param| {
            let mut found = json!({
                "index": param.index,
                "name": param.name,
                "sql_type": param.sql_type,
                "nullable": nullable(param.nullability),
            });
            if let Some(typescript) = &typescript {
                found["type"] = json!(typescript.sql(param.sql_type.as_deref(), None));
            } else if language == Language::Python {
                found["type"] = json!(param.python_type);
            }
            if language == Language::Go {
                found["types"] = json!(param.sql_type.as_deref().and_then(|sql_type| go::binds(known, sql_type)));
                found["placeholder"] = json!(go::placeholder(known, param.index));
                found["configured"] = json!(asked.overrides.as_ref().zip(param.sql_type.as_deref()).and_then(|(types, sql_type)| types.for_type(sql_type)));
            }
            found
        }).collect::<Vec<_>>(),
        "diagnostics": diagnostics,
        "dialect": named,
    });
    if language == Language::Go {
        answer["database"] = json!(go::database(known, named));
    }
    answer
}

fn arm_types(
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
    asked: &Asked,
) -> Vec<Vec<String>> {
    let Some(Ok(types)) = asked.typescript.as_ref().map(|ts| ts.for_dialect(dialect)) else {
        return Vec::new();
    };
    let (routed, schema) = route(sql, dialect, schema);
    let arms = parse(sql, routed).arm_columns(schema).unwrap_or_default();
    arms.iter()
        .map(|columns| {
            columns
                .iter()
                .map(|column| match column.python_type.as_deref() {
                    Some("None") => "null".to_string(),
                    python => {
                        let sql_type = column
                            .sql_type
                            .as_deref()
                            .or_else(|| constant_sql_type(python?));
                        types.column(column, sql_type)
                    }
                })
                .collect()
        })
        .collect()
}

fn go_column(
    found: &mut Value,
    dialect: Option<analyzer::SqlDialect>,
    sql_type: Option<&str>,
    python_type: Option<&str>,
    nullable: bool,
) {
    let scans = sql_type.and_then(|sql_type| go::scans(dialect, sql_type, python_type));
    found["type"] = json!(scans
        .as_deref()
        .and_then(<[_]>::first)
        .map(|best| go::field(best, nullable)));
    found["types"] = json!(scans);
}

fn composite_fields(
    sql_type: &str,
    dialect: &str,
    known: Option<analyzer::SqlDialect>,
    schema: &SchemaData,
    depth: usize,
) -> Option<Value> {
    let mut element = sql_type;
    while let Some(inner) = element
        .strip_prefix("ARRAY<")
        .and_then(|e| e.strip_suffix('>'))
    {
        element = inner;
    }
    let fields = analyzer::composite_columns(element, dialect, schema).filter(|_| depth < 32)?;
    Some(json!(fields
        .iter()
        .map(|field| {
            let mut found = json!({
                "name": field.name,
                "sql_type": field.sql_type,
                "nullable": field.nullability != Nullability::NonNull,
            });
            go_column(
                &mut found,
                known,
                field.sql_type.as_deref(),
                field.python_type.as_deref(),
                field.nullability != Nullability::NonNull,
            );
            if let Some(fields) = field
                .sql_type
                .as_deref()
                .and_then(|sql_type| composite_fields(sql_type, dialect, known, schema, depth + 1))
            {
                found["fields"] = fields;
            }
            found
        })
        .collect::<Vec<_>>()))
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
        return jiter::serde::from_str::<serde::de::IgnoredAny>(text)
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
        JsonShape::Strings(labels) => json!({"strings": labels}),
        JsonShape::Integers(labels) => json!({"integers": labels}),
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

fn completed(list: Value) -> Value {
    let mut list: CompletionList = serde_json::from_value(list).unwrap_or_default();
    list.items = list
        .items
        .into_iter()
        .map(sqlty_lsp::editor::resolve)
        .collect();
    json!(list)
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

impl project::Files for Request {
    fn read(&self, path: &Path) -> Read {
        match path.to_str().and_then(|path| self.files.get(path)) {
            Some(Some(text)) => Read::Text(text.as_bytes().to_vec()),
            Some(None) => Read::Missing,
            None => Read::Unread,
        }
    }

    fn list(&self, path: &Path) -> project::Listing {
        let kind = |dir: bool| match dir {
            true => project::Kind::Dir,
            false => project::Kind::File,
        };
        match path.to_str().and_then(|path| self.listings.get(path)) {
            Some(Some(entries)) => project::Listing::Entries(
                entries
                    .iter()
                    .map(|(name, dir)| (name.clone(), kind(*dir)))
                    .collect(),
            ),
            Some(None) => project::Listing::Missing,
            None => project::Listing::Unread,
        }
    }
}

fn schema(request: &Request) -> Value {
    match project::schema_files(&request.entries, Path::new(&request.path), request) {
        Ok((files, _)) => json!({ "files": files }),
        Err(error) => unfound(error),
    }
}

fn project(request: &Request) -> Value {
    match project::find(Path::new(&request.path), request) {
        Ok(Some(found)) => {
            let mut table = found.config.table;
            if let Some(file) = &request.file {
                let base = found.file.parent().unwrap_or(Path::new(""));
                let missing = |_: &Path| Read::Missing;
                let route = project::route(&table, base, Path::new(file), &missing);
                table = project::file_table(&table, &route);
            }
            json!({ "config": table, "file": found.file })
        }
        Ok(None) => Value::Null,
        Err(error) => unfound(error),
    }
}

fn unfound(error: FindError) -> Value {
    match error {
        FindError::Need(path) => json!({ "need": path }),
        FindError::Syntax(message) => json!({ "warning": message }),
        error => json!({ "error": error.to_string() }),
    }
}
