use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::parser::{Section, Unit};
use super::{harness, sql};
use ruff_python_ast::token::TokenKind;
use ruff_python_ast::visitor::{walk_expr, Visitor};
use ruff_python_ast::Expr;
use ruff_text_size::Ranged;
use sqlty_python::checker::Diagnostic;
use sqlty_python::index::{defines_helpers, helpers_of, Builder, HelperIndex, Module, Roots};
use sqlty_python::json_types::JsonTypes;
use sqlty_python::options::Options;
use sqlty_python::rewriter::ImportStyle;
use sqlty_python::row_types::RowStyle;
use sqlty_python::rules::RuleConfig;
use sqlty_python::suppress;
use sqlty_python::templates::FieldReader;
use sqlty_python::types::extract::extract_type_definitions;
use sqlty_python::types::info::{Annotation, Kind, TypeInfo};
use sqlty_python::types::symbols::Source;
use sqlty_python::types::ty::Ty;
use sqlty_python::{
    breaking, check, config, fixer, json_types, locate, params, queries, rewriter, row_types, rows,
};
use sqlty_sql::analyzer::{self, CandidateKind, Definition, Schema};
use sqlty_sql::highlight::Highlight;
use sqlty_sql::migrations::MigrationTool;

const VERSION: (u8, u8) = (3, 14);
const PYTHON: [&str; 12] = [
    "error",
    "rewritten",
    "rewritten-file",
    "fixed",
    "stripped",
    "completions",
    "hover",
    "definition",
    "signature",
    "highlighted",
    "rows",
    "drivers",
];
const COMPLETIONS_SHOWN: usize = 10;
const MAX_QUERY_VARIANTS: i64 = 64;

/// sqruff's findings in a module, passed in so this harness need not depend on sqruff.
pub type Lint = fn(&str, &str, &ImportStyle, Option<&Path>) -> Vec<check::Lint>;
/// sqruff's layout of a module's queries.
pub type Format = fn(&str, &str, &ImportStyle, Option<&Path>) -> String;
/// The Python assertions; with `sqruff`, only those that need its linter or formatter.
/// With `version`, the sections that set no Python version are read as that environment's
/// Python, and those that set another one are left out.
pub struct Python {
    pub sqruff: Option<(Lint, Format)>,
    pub version: Option<(u8, u8)>,
}

impl harness::Runner for Python {
    fn owns(&self, section: &Section, unit: &Unit, kind: &str) -> bool {
        if self
            .version
            .is_some_and(|version| pinned(section).is_some_and(|pin| pin != version))
        {
            return false;
        }
        if self.sqruff.is_some() {
            return unit.lang == "python"
                && (kind == "formatted" || kind == "error" && lints(section));
        }
        if unit.lang == "sql" && kind == "fixed" {
            return unit.migration;
        }
        if unit.lang == "sql" && kind != "error" {
            return sql::KINDS.contains(&kind) && section.setting("driver").is_some();
        }
        PYTHON.contains(&kind) && !(kind == "error" && lints(section))
    }

    fn compute(&self, section: &Section, unit: &Unit, kind: &str) -> Result<String, String> {
        let run = Run::new(section, self.sqruff, self.version)?;
        if unit.migration {
            let fixed = |text: &str| {
                let edits = migration_diagnostics(section, &run, text)
                    .into_iter()
                    .flat_map(|diagnostic| diagnostic.fix)
                    .collect();
                sqlty_python::edit::apply_edits(text, edits).0
            };
            let once = fixed(&fixed(&unit.text()));
            if fixed(&once) != once {
                return Err(format!("fixing again changes the fixed migration:\n{once}"));
            }
            return Ok(once);
        }
        if unit.lang == "sql" {
            return sql::compute(section, unit, kind, run.schema.as_ref());
        }
        run.compute(unit, kind)
    }

    fn diagnostics(&self, section: &Section, unit: &Unit) -> Result<Vec<harness::Found>, String> {
        let run = Run::new(section, self.sqruff, self.version)?;
        let text = unit.text();
        let own = run.schema.as_ref();
        let found = match (&run.against, unit.lang) {
            _ if unit.migration => migration_diagnostics(section, &run, &text),
            _ if unit.schema => {
                let types = sql::types(section, Vec::new());
                let overrides = analyzer::TypeOverrides::new(&types, run.dialect)?;
                let (schema, _) =
                    analyzer::load_schema_with_overrides(&text, run.dialect, overrides);
                let files = [(text.as_str(), &run.rules)];
                sqlty_python::migrations::check_schema(&schema, &files)
                    .into_iter()
                    .flatten()
                    .collect()
            }
            (None, "sql") => run.queries(&text, own)?,
            (None, _) => run.check(&text, own, unit.module.as_deref())?,
            (Some(against), "sql") => {
                let own = run.queries(&text, own)?;
                let found = run.queries(&text, Some(against))?;
                breaking::breaking(&own, found, key, |_| "")
                    .into_iter()
                    .filter(|d| d.rule.name() != "unused-ignore")
                    .collect()
            }
            (Some(against), _) => {
                let module = unit.module.as_deref();
                let own = run.check(&text, own, module)?;
                let found = run.check(&text, Some(against), module)?;
                breaking::breaking(&own, found, key, |d| d.rule.name())
            }
        };
        let md_lines = unit.md_lines();
        let column = |offset: usize, line: usize| {
            let (at, col) = position(&text, offset);
            if at == line {
                col.to_string()
            } else {
                format!("{:+}.{col}", at as isize - line as isize)
            }
        };
        Ok(found
            .into_iter()
            .map(|d| {
                let mut message = d.message;
                for related in &d.related {
                    message.push_str(&format!(
                        " | related[{}:{}]: {}",
                        column(related.span.start, d.line),
                        column(related.span.end, d.line),
                        related.message
                    ));
                }
                (
                    md_lines[d.line - 1],
                    d.rule.name().to_string(),
                    message,
                    format!(
                        "[{}:{}]",
                        column(d.span.start, d.line),
                        column(d.span.end, d.line)
                    ),
                )
            })
            .collect())
    }
}

fn migration_diagnostics(section: &Section, run: &Run, text: &str) -> Vec<Diagnostic> {
    let baseline = section.files.get("against.sql").map_or("", String::as_str);
    let style = ImportStyle::default();
    let writers: Vec<(String, String)> = section
        .files
        .iter()
        .filter(|(path, _)| path.ends_with(".py"))
        .flat_map(|(path, text)| sqlty_python::migrations::queries_of(path, text, &style, None))
        .collect();
    let files = [(text, &run.rules)];
    let tool = section
        .str_setting("migration-tool")
        .and_then(MigrationTool::parse);
    sqlty_python::migrations::check_migrations_with(baseline, &files, &writers, tool)
        .into_iter()
        .flatten()
        .collect()
}

fn key(found: &Diagnostic) -> (usize, &'static str, String) {
    (found.line, found.rule.name(), found.message.clone())
}

fn lints(section: &Section) -> bool {
    section
        .setting("rules")
        .and_then(|rules| rules.get("sqruff"))
        .and_then(toml::Value::as_str)
        .is_some_and(|severity| severity != "ignore")
}

fn sqruff_project(section: &Section) -> Option<PathBuf> {
    let text = section.files.get(".sqruff.ini")?;
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    let dir = std::env::temp_dir().join(format!("sqlty-mdtest-sqruff-{:x}", hasher.finish()));
    std::fs::create_dir_all(&dir).unwrap();
    let partial = dir.join(format!(".sqruff.ini.{}", std::process::id()));
    std::fs::write(&partial, text).unwrap();
    std::fs::rename(&partial, dir.join(".sqruff.ini")).unwrap();
    Some(dir)
}

struct Run<'s> {
    section: &'s Section,
    dialect: &'static str,
    schema: Option<Schema>,
    import_style: Option<&'s str>,
    untyped: bool,
    json_types: JsonTypes,
    row_style: RowStyle,
    param_types: bool,
    closed_params: bool,
    version: (u8, u8),
    rules: RuleConfig,
    variants: Option<usize>,
    coerce: HashSet<String>,
    helpers: Option<Arc<HelperIndex>>,
    against: Option<Schema>,
    sqruff: Option<(Lint, Format)>,
    project: Option<PathBuf>,
}

impl<'s> Run<'s> {
    fn new(
        section: &'s Section,
        sqruff: Option<(Lint, Format)>,
        environment: Option<(u8, u8)>,
    ) -> Result<Self, String> {
        let dialect = sql::dialect(section.str_setting("dialect").unwrap_or("postgres"));
        let defaults = section
            .str_setting("driver")
            .map(|driver| config::driver_types(driver, dialect))
            .unwrap_or_default();
        let schema = schema(section, defaults)?;
        let flag = |key: &str, default: bool| {
            section
                .setting(key)
                .and_then(toml::Value::as_bool)
                .unwrap_or(default)
        };
        let rules = section.setting("rules").map(|rules| {
            config::rule_entries(Some(rules))
                .into_iter()
                .collect::<HashMap<_, _>>()
        });
        let explicit = pinned(section);
        let version = explicit.or(environment).unwrap_or(VERSION);
        Ok(Run {
            section,
            dialect,
            schema,
            import_style: section.str_setting("import-style"),
            untyped: section.str_setting("untyped") == Some("sentinel"),
            json_types: section
                .str_setting("json-types")
                .and_then(JsonTypes::parse)
                .unwrap_or_default(),
            param_types: flag("param-types", true),
            row_style: section
                .str_setting("row-style")
                .and_then(RowStyle::parse)
                .unwrap_or_default(),
            closed_params: explicit.is_some_and(|version| version >= (3, 15)),
            version,
            rules: RuleConfig::from_overrides(rules).map_err(|e| e.to_string())?,
            variants: flag("preview", true).then(|| {
                let max = section.setting("max-query-variants");
                let max = max.and_then(toml::Value::as_integer);
                usize::try_from(max.unwrap_or(MAX_QUERY_VARIANTS)).unwrap()
            }),
            coerce: section
                .setting("coerce-row-types")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str().map(str::to_string))
                .collect(),
            helpers: helpers(section, version),
            against: section
                .files
                .get("against.sql")
                .map(|sql| analyzer::load_schema_with_skipped(sql, dialect).0),
            sqruff,
            project: sqruff_project(section),
        })
    }

    fn options(&self, untyped: bool) -> Result<Options<'_>, String> {
        Options::new(
            self.dialect,
            self.schema.as_deref(),
            self.import_style,
            untyped,
        )
        .map_err(|e| e.to_string())
    }

    fn style(&self) -> Result<ImportStyle, String> {
        ImportStyle::parse(self.import_style).map_err(|e| e.to_string())
    }

    fn compute(&self, unit: &Unit, kind: &str) -> Result<String, String> {
        let text = unit.text();
        let text = text.as_str();
        let module = unit.module.as_deref();
        Ok(match kind {
            "rewritten" => {
                let rewritten = parses(text, self.rewrite(text, module)?, true)?;
                without_imports(&rewritten, &self.imports())
                    .trim()
                    .to_string()
            }
            "rewritten-file" => parses(text, self.rewrite(text, module)?, true)?
                .trim()
                .to_string(),
            "fixed" => {
                let fixed = parses(text, self.fix(text, module)?, false)?;
                let again = self.fix(&fixed, module)?;
                if again != fixed {
                    return Err(format!(
                        "check --fix is not idempotent; a second run gives:\n{again}"
                    ));
                }
                fixed.trim().to_string()
            }
            "formatted" => {
                let (_, format) = self.sqruff.ok_or("`# formatted:` runs in sqlty-format")?;
                let style = self.style()?;
                let project = self.project.as_deref();
                let formatted = parses(text, format(text, self.dialect, &style, project), false)?;
                let again = format(&formatted, self.dialect, &style, project);
                if again != formatted {
                    return Err(format!(
                        "format is not idempotent; a second run gives:\n{again}"
                    ));
                }
                formatted.trim().to_string()
            }
            "stripped" => {
                let stripped = rewriter::strip_source(text, &self.style()?);
                parses(text, stripped, true)?.trim().to_string()
            }
            "completions" => {
                let offset = self.cursor(unit, kind)?;
                let queries = self.queries_of(unit, text)?;
                let found =
                    locate::complete(&queries, offset, self.dialect, self.schema.as_deref(), 200);
                match found {
                    Some(found) if !found.candidates.is_empty() => {
                        let more = found.incomplete || found.candidates.len() > COMPLETIONS_SHOWN;
                        let mut lines: Vec<String> = found
                            .candidates
                            .into_iter()
                            .take(COMPLETIONS_SHOWN)
                            .map(|c| {
                                let detail = c.detail.filter(|d| !d.is_empty());
                                let detail = detail.as_deref().unwrap_or("-");
                                format!("{} {} {detail}", c.label, candidate_kind(c.kind))
                            })
                            .collect();
                        if more {
                            lines.push("...".to_string());
                        }
                        lines.join("\n")
                    }
                    _ => "None".to_string(),
                }
            }
            "hover" => {
                let offset = self.cursor(unit, kind)?;
                let queries = self.queries_of(unit, text)?;
                locate::hover(&queries, offset, self.dialect, self.schema.as_deref())
                    .map_or_else(|| "None".to_string(), |found| found.contents)
            }
            "definition" => {
                let offset = self.cursor(unit, kind)?;
                let queries = self.queries_of(unit, text)?;
                let sql = self.section.schema_sql();
                let schema = self.schema.as_deref();
                match locate::definition(&queries, offset, self.dialect, schema, sql.as_deref()) {
                    Some(Definition::Query(range)) => format!("query {}", &text[range]),
                    Some(Definition::Schema(range)) => self.in_schema(range),
                    None => "None".to_string(),
                }
            }
            "signature" => {
                let offset = self.cursor(unit, kind)?;
                let queries = self.queries_of(unit, text)?;
                locate::signature_help(&queries, offset, self.dialect, self.schema.as_deref())
                    .map_or_else(|| "None".to_string(), |help| signature_lines(&help))
            }
            "highlighted" => {
                let queries = self.queries_of(unit, text)?;
                let lines: Vec<String> = queries
                    .highlights(self.dialect, self.schema.as_deref())
                    .into_iter()
                    .flat_map(|(range, kind)| {
                        text[range]
                            .lines()
                            .filter(|line| !line.trim().is_empty())
                            .map(|line| format!("{} {line}", highlight_kind(kind)))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                lines_or_none(&lines)
            }
            "rows" => self.rows(text),
            "drivers" => {
                let facts = sqlty_python::module::facts(text, self.version);
                let lines: Vec<String> = facts
                    .map(|facts| facts.driver_calls)
                    .unwrap_or_default()
                    .iter()
                    .map(|call| format!("{} {}", call.line, call.entry))
                    .collect();
                lines_or_none(&lines)
            }
            _ => return Err(format!("not a Python assertion: {kind}")),
        })
    }

    fn rows(&self, text: &str) -> String {
        let Some(source) = Source::new(text, self.version) else {
            return "None".to_string();
        };
        let index = self.helpers.as_ref().map(|index| index.types());
        let found = extract_type_definitions(&Arc::new(source), index.as_ref(), None);
        let lines: Vec<String> = found
            .iter()
            .flat_map(|(name, info)| row_lines(name, info))
            .collect();
        lines_or_none(&lines)
    }

    fn rewrite(&self, text: &str, module: Option<&str>) -> Result<String, String> {
        let types = self.helpers.as_ref().map(|index| index.types());
        let options = self.options(self.untyped)?;
        let options = &*check::in_text(&options, (text, self.version), types.as_ref(), module);
        let fields = FieldReader::new(self.version, self.helpers.as_deref(), None);
        let rewritten = rewriter::rewrite_module(text, options, false, &fields.read(text));
        self.typed(text, rewritten, options)
    }

    fn fix(&self, text: &str, module: Option<&str>) -> Result<String, String> {
        let parsed = Source::new(text, self.version);
        let types = self.helpers.as_ref().map(|index| index.types());
        let options = self.options(self.untyped)?;
        let options = &*check::in_module(&options, parsed.as_ref(), types.as_ref(), module);
        let fixed = fixer::fix_module(
            text,
            parsed.as_ref(),
            options,
            &self.rules,
            self.helpers.as_deref(),
            module,
        );
        self.typed(text, fixed, options)
    }

    fn typed(
        &self,
        text: &str,
        mut written: String,
        options: &Options<'_>,
    ) -> Result<String, String> {
        let options = Options {
            own: options.own.clone(),
            ..self.options(false)?
        };
        if written != text {
            written = json_types::add_json_types(&written, &options, self.json_types, self.version);
        }
        written = row_types::add_row_types(text, &written, &options, self.row_style, self.version);
        if self.param_types {
            written = params::add_param_types(&written, &options, self.closed_params);
        }
        Ok(written)
    }

    fn check(
        &self,
        text: &str,
        schema: Option<&Schema>,
        module: Option<&str>,
    ) -> Result<Vec<Diagnostic>, String> {
        let options = Options::new(
            self.dialect,
            schema.map(|s| &**s),
            self.import_style,
            self.untyped,
        )
        .map_err(|e| e.to_string())?;
        let types = self.helpers.as_ref().map(|index| index.types());
        let settings = rows::Settings {
            options: &options,
            rules: &self.rules,
            index: types.as_ref(),
            module,
            coerce: &self.coerce,
        };
        let has_schema =
            schema.is_some_and(|schema| !schema.databases().is_some_and(|all| all.absent));
        let run = check::Run {
            settings: &settings,
            has_schema,
            lint: &|text: &str| match (self.sqruff, self.style()) {
                (Some((lint, _)), Ok(style)) => {
                    lint(text, self.dialect, &style, self.project.as_deref())
                }
                _ => Vec::new(),
            },
            helpers: self.helpers.as_deref(),
            variants: self.variants,
        };
        let parsed = Source::new(text, self.version).map(Arc::new);
        let found = check::module(text, parsed.as_ref(), &run);
        let ignores = match &parsed {
            Some(parsed) => suppress::ignores(parsed),
            None => suppress::unparsed_ignores(text),
        };
        let needed = found.needed;
        Ok(suppress::apply(&ignores, found.diagnostics, &self.rules)
            .into_iter()
            .filter(|reported| {
                !reported
                    .redundant
                    .as_ref()
                    .is_some_and(|key| needed.contains(key))
            })
            .map(|reported| reported.diagnostic)
            .collect())
    }

    fn queries(&self, text: &str, schema: Option<&Schema>) -> Result<Vec<Diagnostic>, String> {
        let format = self.section.str_setting("query-format").unwrap_or("auto");
        let format = format
            .parse::<queries::Format>()
            .map_err(|()| format!("unknown query-format {format}"))?;
        let options = Options::new(self.dialect, schema.map(|s| &**s), None, false)
            .map_err(|e| e.to_string())?;
        Ok(queries::check_queries(
            text,
            format,
            "queries",
            &options,
            &self.rules,
        ))
    }

    fn queries_of<'t>(&self, unit: &Unit, text: &'t str) -> Result<locate::Queries<'t>, String> {
        if unit.lang == "ts" {
            let tags = sqlty_python::tagged::Tags::default();
            return Ok(locate::Queries::tagged(text, &tags, self.dialect));
        }
        let starts: Vec<usize> = Source::new(text, self.version)
            .map(|parsed| {
                check::sites(&parsed, self.helpers.as_deref(), None, None)
                    .into_iter()
                    .filter_map(|site| site.start)
                    .collect()
            })
            .unwrap_or_default();
        Ok(locate::Queries::new(text, &self.style()?, &starts))
    }

    fn in_schema(&self, range: std::ops::Range<usize>) -> String {
        let mut start = 0;
        for (name, text) in self.section.schema_files() {
            let end = start + text.len();
            if range.start <= end {
                let at = range.start - start;
                let line = text[..at].matches('\n').count() + 1;
                return format!("{name}:{line} {}", &text[at..range.end - start]);
            }
            start = end + 1;
        }
        "None".to_string()
    }

    fn cursor(&self, unit: &Unit, kind: &str) -> Result<usize, String> {
        let (line, column) = unit
            .cursor()
            .ok_or_else(|| format!("`# {kind}:` needs a <CURSOR> in the code"))?;
        let text = unit.text();
        let start: usize = text
            .split_inclusive('\n')
            .take(line - 1)
            .map(str::len)
            .sum();
        Ok(start + column - 1)
    }

    fn imports(&self) -> HashSet<String> {
        let style = self
            .import_style
            .unwrap_or("from sqlty import SQL")
            .trim()
            .to_string();
        let mut imports: HashSet<String> = ["import datetime", "import typing", "import uuid"]
            .into_iter()
            .map(str::to_string)
            .collect();
        if style.starts_with("from ") {
            imports.insert("from sqlty import UNTYPED".to_string());
            imports.insert("from sqlty import SQLTemplate".to_string());
        }
        imports.insert(style);
        imports
    }
}

fn helpers(section: &Section, version: (u8, u8)) -> Option<Arc<HelperIndex>> {
    let modules: Vec<(String, &String)> = section
        .files
        .iter()
        .filter_map(|(path, text)| {
            let module = path.strip_suffix(".py")?.replace('/', ".");
            Some((module, text))
        })
        .collect();
    let function = |f: &toml::Value, database: Option<&str>| {
        let key = |key: &str| f.get(key).and_then(toml::Value::as_str).map(str::to_string);
        (
            key("import-path").unwrap(),
            key("query-param").unwrap(),
            key("return-type-param"),
            database.map(str::to_string),
        )
    };
    let array = |value: Option<&toml::Value>| {
        value
            .and_then(toml::Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let mut functions: Vec<_> = array(section.setting("functions"))
        .iter()
        .map(|f| function(f, None))
        .collect();
    let databases = section.setting("databases").and_then(toml::Value::as_table);
    for (name, database) in databases.into_iter().flatten() {
        for f in array(database.get("functions")) {
            functions.push(function(&f, Some(name)));
        }
    }
    if modules.is_empty() && functions.is_empty() {
        return None;
    }
    let mut index = Builder::new(version);
    for (module, text) in modules {
        let source = Module::new(Arc::from(text.as_str()), &module, version);
        let found = defines_helpers(text)
            .then(|| source.source().map(|parsed| helpers_of(parsed)))
            .flatten()
            .unwrap_or_default();
        let name = module.strip_suffix(".__init__").unwrap_or(&module);
        index.add_found(name, Arc::new(source), &found);
    }
    for (path, query, row, database) in functions {
        let roots = Roots {
            paths: &[],
            read: &|_| None,
        };
        index.register(&path, &query, row.as_deref(), roots, database.as_deref());
    }
    Some(index.build())
}

fn schema(section: &Section, defaults: Vec<(String, String)>) -> Result<Option<Schema>, String> {
    static LOADED: Mutex<BTreeMap<(PathBuf, usize), Option<Schema>>> = Mutex::new(BTreeMap::new());
    let key = (section.path.clone(), section.line);
    if let Some(schema) = LOADED.lock().unwrap().get(&key) {
        return Ok(schema.clone());
    }
    let schema = sql::schema(section, &sql::types(section, defaults))?;
    LOADED.lock().unwrap().insert(key, schema.clone());
    Ok(schema)
}

fn pinned(section: &Section) -> Option<(u8, u8)> {
    let requires = section
        .config
        .get("project")
        .and_then(|project| project.get("requires-python"))
        .and_then(toml::Value::as_str);
    section
        .str_setting("python-version")
        .and_then(config::python_version)
        .or(requires.and_then(lower_bound))
}

fn lower_bound(requires: &str) -> Option<(u8, u8)> {
    let bound = regex::Regex::new(r"(?:>=|~=|==)\s*(\d+)\.(\d+)").unwrap();
    bound
        .captures_iter(requires)
        .map(|found| (found[1].parse().unwrap(), found[2].parse().unwrap()))
        .min()
        .map(config::supported_python)
}

fn row_lines(name: &str, info: &TypeInfo) -> Vec<String> {
    let mut head = vec![name.to_string(), info.kind.as_str().to_string()];
    if info.name != name {
        head.push(format!("as {}", info.name));
    }
    if !info.type_params.is_empty() {
        head.push(format!("params={}", info.type_params.join(",")));
    }
    if info.closed {
        head.push("closed".to_string());
    }
    if let Some(extra) = &info.extra_items {
        let tp = info
            .extra_items_type
            .as_ref()
            .map_or_else(|| resolved(extra, "?"), shown);
        let tp = if info.extra_items_readonly {
            format!("ReadOnly[{tp}]")
        } else {
            tp
        };
        head.push(format!("extra_items={tp}"));
    }
    if info.owner != info.name {
        head.push(format!("owner={}", info.owner));
    }
    if !info.bases.is_empty() {
        head.push(format!("bases={}", info.bases.join(",")));
    }
    if info.allows_extra {
        head.push("allows_extra".to_string());
    }
    let mut lines = vec![head.join(" ")];
    lines.extend(info.errors.iter().map(|error| format!("  error: {error}")));
    for (field, written) in &info.fields {
        let annotation = info
            .annotations
            .get(field)
            .map_or_else(|| written.clone(), Annotation::unparse);
        let tp = info.field_types.get(field).and_then(Option::as_ref);
        let tp = tp.map_or("?".to_string(), shown);
        let optional = if info.required.contains(field) {
            ""
        } else {
            "?"
        };
        let mut line = format!("  {field}{optional}: {}", resolved(&annotation, &tp));
        if info.lax.contains(field) {
            line.push_str(" lax");
        }
        if info.opaque.contains(field) {
            line.push_str(" opaque");
        }
        let columns = info.column_names(field);
        if info.kind == Kind::BaseModel && columns != [field.as_str()] {
            line.push_str(&format!(" columns={}", columns.join(",")));
        }
        let coerced = info.coerced.as_ref().map(|types| {
            let tp = types.get(field).and_then(Option::as_ref);
            tp.map_or("?".to_string(), shown)
        });
        if let Some(coerced) = coerced.filter(|coerced| *coerced != tp) {
            line.push_str(&format!(" coerced={coerced}"));
        }
        lines.push(line);
    }
    lines
}

fn resolved(written: &str, tp: &str) -> String {
    if written == tp {
        written.to_string()
    } else {
        format!("{written} -> {tp}")
    }
}

fn shown(tp: &Ty) -> String {
    let repr = tp.repr();
    repr.strip_prefix("<class '")
        .and_then(|name| name.strip_suffix("'>"))
        .map_or_else(|| repr.clone(), str::to_string)
}

fn position(text: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let before = &text[..offset];
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    (
        before.matches('\n').count() + 1,
        before[start..].chars().count() + 1,
    )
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

fn highlight_kind(kind: Highlight) -> String {
    std::iter::once(kind.token_type())
        .chain(kind.modifiers().iter().copied())
        .collect::<Vec<_>>()
        .join(".")
}

fn parses(source: &str, output: String, same_strings: bool) -> Result<String, String> {
    if ruff_python_parser::parse_module(source).is_err() {
        return Ok(output);
    }
    if let Err(error) = ruff_python_parser::parse_module(&output) {
        return Err(format!("output is not valid Python ({error}):\n{output}"));
    }
    let (written, original) = (without_generated(&output), without_generated(source));
    if comments(&written) != comments(&original) {
        return Err(format!(
            "output changes the comments of the source:\n{output}"
        ));
    }
    if same_strings && strings(&written) != strings(&original) {
        return Err(format!(
            "output changes the strings of the source:\n{output}"
        ));
    }
    Ok(output)
}

fn without_generated(source: &str) -> String {
    let generated = regex::Regex::new(
        r"# sqlty: generated\r?\n(?:(?:@dataclasses\.dataclass\r?\n)?class [^\r\n]*:\r?\n(?:    [^\r\n]*\r?\n)+|\w+ = typing\.TypedDict\([^\r\n]*\)\r?\n)",
    )
    .unwrap();
    generated.replace_all(source, "").into_owned()
}

fn comments(source: &str) -> Vec<String> {
    let Ok(parsed) = ruff_python_parser::parse_module(source) else {
        return Vec::new();
    };
    let mut found: Vec<String> = parsed
        .tokens()
        .iter()
        .filter(|token| token.kind() == TokenKind::Comment)
        .map(|token| source[token.range()].to_string())
        .collect();
    found.sort();
    found
}

fn strings(source: &str) -> Vec<String> {
    #[derive(Default)]
    struct Strings {
        found: Vec<String>,
    }
    impl<'a> Visitor<'a> for Strings {
        fn visit_expr(&mut self, expr: &'a Expr) {
            match expr {
                Expr::StringLiteral(literal) => self.found.push(literal.value.to_str().to_string()),
                Expr::Call(call) if call.func.is_subscript_expr() => {
                    if let Expr::Subscript(wrapper) = &*call.func {
                        self.visit_expr(&wrapper.value);
                    }
                    self.visit_arguments(&call.arguments);
                }
                _ => walk_expr(self, expr),
            }
        }
    }
    let Ok(parsed) = ruff_python_parser::parse_module(source) else {
        return Vec::new();
    };
    let mut strings = Strings::default();
    strings.visit_body(&parsed.syntax().body);
    strings.found.sort();
    strings.found
}

fn without_imports(source: &str, imports: &HashSet<String>) -> String {
    source
        .lines()
        .filter_map(|line| {
            let mut line = line;
            while let Some((head, rest)) = line.split_once("; ") {
                if !imports.contains(head) {
                    break;
                }
                line = rest;
            }
            (!imports.contains(line.trim_end())).then_some(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn signature_lines(help: &analyzer::SignatureHelp) -> String {
    let lines: Vec<String> = help
        .signatures
        .iter()
        .enumerate()
        .map(|(at, signature)| {
            if at != help.active_signature {
                return signature.label.to_string();
            }
            let label = match help.active_parameter.map(|p| signature.parameters[p].label) {
                Some((start, end)) => {
                    let label = signature.label;
                    format!(
                        "{}**{}**{}",
                        &label[..start],
                        &label[start..end],
                        &label[end..]
                    )
                }
                None => signature.label.to_string(),
            };
            format!("> {label}")
        })
        .collect();
    lines.join("\n")
}

fn lines_or_none(lines: &[String]) -> String {
    if lines.is_empty() {
        "None".to_string()
    } else {
        lines.join("\n")
    }
}
