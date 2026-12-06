//! `sqlty format`: the query strings of Python source laid out by [sqruff]'s layout rules.
//!
//! A query is formatted when it is one plain triple-quoted literal without a backslash, so
//! its text is the source text and needs no escaping. The marker line, the indentation of
//! the first line and the whitespace before the closing quotes are kept. Only whitespace
//! changes: a result that moves any other character, or a placeholder, is dropped.
//!
//! [sqruff]: https://github.com/quarylabs/sqruff
//!
//! ```
//! use sqlty_format::format_source;
//! use sqlty_python::rewriter::ImportStyle;
//!
//! let style = ImportStyle::parse(None).unwrap();
//! let source = "q = \"\"\"--sql\nselect id,name from users where id=%s\"\"\"\n";
//! assert_eq!(
//!     format_source(source, "postgres", &style, None),
//!     "q = \"\"\"--sql\nselect\n    id,\n    name\nfrom users\nwhere id = %s\"\"\"\n",
//! );
//! ```

#![cfg_attr(coverage_nightly, feature(coverage_attribute), allow(unused_features))]

/// Checking a module with the SQL linter wired in, then applying its ignore comments.
pub mod pipeline;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{LazyLock, Mutex, PoisonError};

use regex::Regex;
use sqlty_python::edit::{apply_edits, Edit};
use sqlty_python::locate::Queries;
use sqlty_python::rewriter::ImportStyle;
use sqruff_lib::core::config::{ConfigLoader, FluffConfig, Value};
use sqruff_lib::core::linter::core::Linter;
use sqruff_lib::core::linter::linted_file::LintedFile;

static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| sqlty_sql::regex(r"%(?:\([^)]*\))?[sbt]|%%|\?|\{\w*\}"));

const MAX_TOKENS: usize = 4096;

fn too_long(query: &str) -> bool {
    let words = query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .count();
    words + query.chars().filter(char::is_ascii_punctuation).count() > MAX_TOKENS
}

/// `source` with its query strings laid out in `dialect`, with the layout settings of the
/// sqruff configuration in `project`; a query sqruff cannot parse, or of more than 4096
/// tokens, is left as it is.
pub fn format_source(
    source: &str,
    dialect: &str,
    style: &ImportStyle,
    project: Option<&Path>,
) -> String {
    with_linter(dialect, Mode::Format, project, |linter| {
        format_with(linter, source, style)
    })
}

fn format_with(linter: &Linter, source: &str, style: &ImportStyle) -> String {
    let queries = Queries::new(source, style, &[]);
    let edits = queries
        .literals()
        .filter_map(|literals| {
            let [literal] = literals else {
                return None;
            };
            let text = &source[literal.clone()];
            let body = ["\"\"\"", "'''"]
                .iter()
                .find_map(|quote| text.strip_prefix(quote)?.strip_suffix(quote))
                .filter(|body| !body.contains('\\'))?;
            let start = literal.start + 3;
            let marker = body.find('\n').map_or(body.len(), |n| n + 1);
            let query = &body[marker..];
            let formatted = format_query(linter, query)?;
            (formatted != query).then(|| Edit::new(start + marker..start + body.len(), formatted))
        })
        .collect();
    apply_edits(source, edits).0
}

/// A finding of sqruff's lint rules in a query string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// The sqruff rule, such as `AM01`.
    pub code: &'static str,
    /// What sqruff says is wrong.
    pub message: String,
    /// The source bytes it is about.
    pub span: Range<usize>,
    /// Where the query's string starts, the line a `# sqlty: ignore` comment is on.
    pub query_start: usize,
}

/// What sqruff's rules, less its layout rules (`sqlty format` owns layout), find in the
/// query strings of `source`, in `dialect`: the core rules, or those the sqruff
/// configuration in `project` selects. A finding on a placeholder is dropped.
///
/// ```
/// use sqlty_format::lint_source;
/// use sqlty_python::rewriter::ImportStyle;
///
/// let style = ImportStyle::parse(None).unwrap();
/// let source = "q = \"--sql\\nSELECT a FROM t GROUP BY 1 ORDER BY a\"\n";
/// let [found] = &lint_source(source, "postgres", &style, None)[..] else { panic!() };
/// assert_eq!(found.code, "AM06");
/// assert_eq!(&source[found.span.clone()], "ORDER BY a");
/// ```
pub fn lint_source(
    source: &str,
    dialect: &str,
    style: &ImportStyle,
    project: Option<&Path>,
) -> Vec<Finding> {
    with_linter(dialect, Mode::Lint, project, |linter| {
        lint_with(linter, source, style)
    })
}

fn lint_with(linter: &Linter, source: &str, style: &ImportStyle) -> Vec<Finding> {
    let queries = Queries::new(source, style, &[]);
    let mut found = Vec::new();
    for literals in queries.literals() {
        let Some(query) = literals.last().and_then(|last| {
            queries
                .at(last.end - 1)
                .or_else(|| queries.at(last.end - 3))
        }) else {
            continue;
        };
        if too_long(&query.text) {
            continue;
        }
        let protected = PLACEHOLDER.replace_all(&query.text, |found: &regex::Captures| {
            "p".repeat(found[0].len())
        });
        let placeholders: Vec<_> = PLACEHOLDER
            .find_iter(&query.text)
            .map(|m| m.range())
            .collect();
        let linted = sqruff(linter, &protected, false);
        for violation in linted.iter().flat_map(LintedFile::violations) {
            let slice = &violation.source_slice;
            let on_placeholder = placeholders.iter().any(|placeholder| {
                placeholder.start < slice.end.max(slice.start + 1) && slice.start < placeholder.end
            });
            let span = query
                .source_offset(slice.start)
                .zip(query.source_offset(slice.end));
            if let (false, Some((start, end))) = (on_placeholder, span) {
                found.push(Finding {
                    code: violation.rule_code(),
                    message: violation.desc().to_string(),
                    span: start..end,
                    query_start: literals[0].start,
                });
            }
        }
    }
    found
}

fn sqruff(linter: &Linter, sql: &str, fix: bool) -> Option<LintedFile> {
    catch_unwind(AssertUnwindSafe(|| linter.lint_string(sql, None, fix)))
        .ok()?
        .ok()
}

fn format_query(linter: &Linter, query: &str) -> Option<String> {
    let trimmed = query.trim_end();
    let body = trimmed.trim_start_matches(['\r', '\n']);
    let lead = &query[..trimmed.len() - body.len()];
    let trail = &query[trimmed.len()..];
    let indent = &body[..body.len() - body.trim_start().len()];
    if body.trim().is_empty() || indent.contains('\n') || too_long(body) {
        return None;
    }
    let dedented = body
        .lines()
        .map(|line| line.strip_prefix(indent).unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");
    let mut values = Vec::new();
    let protected = PLACEHOLDER.replace_all(&dedented, |found: &regex::Captures| {
        values.push(found[0].to_string());
        format!("__sqlty_{}__", values.len() - 1)
    });
    let fixed = sqruff(linter, &protected, true)?.fix_string();
    let mut restored = fixed.trim_end().to_string();
    for (i, value) in values.iter().enumerate() {
        let name = format!("__sqlty_{i}__");
        if restored.matches(&name).count() != 1 {
            return None;
        }
        restored = restored.replace(&name, value);
    }
    let words = |text: &str| -> String { text.split_whitespace().collect() };
    if words(&restored) != words(body) {
        return None;
    }
    let indented: Vec<String> = restored
        .lines()
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("{indent}{line}")
            }
        })
        .collect();
    Some(format!("{lead}{}{trail}", indented.join("\n")))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Mode {
    Lint,
    Format,
}

fn with_linter<T>(
    dialect: &str,
    mode: Mode,
    project: Option<&Path>,
    f: impl FnOnce(&Linter) -> T,
) -> T {
    type Key = (String, Mode, Option<PathBuf>);
    thread_local! {
        static LINTERS: RefCell<HashMap<Key, Rc<Linter>>> = RefCell::default();
    }
    let configured = project.filter(|project| project_config(dialect, mode, project).is_some());
    let key = (dialect.to_string(), mode, configured.map(Path::to_path_buf));
    let linter = LINTERS.with_borrow_mut(|linters| {
        Rc::clone(linters.entry(key).or_insert_with(|| {
            let config = configured
                .and_then(|project| project_config(dialect, mode, project))
                .unwrap_or_else(|| config(dialect, mode));
            Rc::new(linter(config))
        }))
    });
    f(&linter)
}

#[expect(clippy::expect_used, reason = "the raw templater is built in")]
fn linter(config: FluffConfig) -> Linter {
    Linter::new(config, None, None, false).expect("the raw templater exists")
}

#[expect(
    clippy::expect_used,
    reason = "the source is written here, in a dialect sqruff knows"
)]
fn config(dialect: &str, mode: Mode) -> FluffConfig {
    let rules = match mode {
        Mode::Lint => "rules = core\nexclude_rules = layout",
        Mode::Format => "rules = layout",
    };
    let dialect = sqruff_dialect(dialect);
    FluffConfig::try_from_source(
        &format!("[sqruff]\ndialect = {dialect}\ntemplater = raw\n{rules}\n"),
        None,
    )
    .expect("sqruff knows every sqlty dialect")
}

fn project_config(dialect: &str, mode: Mode, project: &Path) -> Option<FluffConfig> {
    type Key = (String, Mode, PathBuf);
    static CONFIGS: LazyLock<Mutex<HashMap<Key, Option<FluffConfig>>>> =
        LazyLock::new(Mutex::default);
    let key = (dialect.to_string(), mode, project.to_path_buf());
    let mut configs = CONFIGS.lock().unwrap_or_else(PoisonError::into_inner);
    configs
        .entry(key)
        .or_insert_with(|| {
            catch_unwind(|| read_config(dialect, mode, project))
                .ok()
                .flatten()
        })
        .clone()
}

#[expect(
    clippy::expect_used,
    reason = "sqruff's loader nests every key under a section"
)]
fn read_config(dialect: &str, mode: Mode, project: &Path) -> Option<FluffConfig> {
    let mut raw = ConfigLoader.try_load_config_at_path(project).ok()?;
    if raw.is_empty() {
        return None;
    }
    let core = raw
        .entry("core".to_string())
        .or_insert_with(|| Value::Map(Default::default()))
        .as_map_mut()
        .expect("sqruff reads `[sqruff]` keys into the `core` map");
    let string = |text: &str| Value::String(text.into());
    core.insert("dialect".to_string(), string(sqruff_dialect(dialect)));
    core.insert("templater".to_string(), string("raw"));
    let excluded = match core.get("exclude_rules") {
        Some(Value::String(rules)) => rules.to_string(),
        Some(Value::Array(rules)) => rules
            .iter()
            .filter_map(Value::as_string)
            .collect::<Vec<_>>()
            .join(","),
        _ => String::new(),
    };
    match mode {
        Mode::Lint => {
            let excluded = [excluded.as_str(), "layout"].join(",");
            core.insert(
                "exclude_rules".to_string(),
                string(excluded.trim_start_matches(',')),
            );
        }
        Mode::Format => {
            core.insert("rules".to_string(), string("layout"));
        }
    }
    let config = FluffConfig::new(raw, None, None);
    linter(config.clone()).rules().ok()?;
    Some(config)
}

fn sqruff_dialect(dialect: &str) -> &str {
    match dialect {
        "generic" => "ansi",
        "mssql" => "tsql",
        "spark" => "sparksql",
        other => other,
    }
}
