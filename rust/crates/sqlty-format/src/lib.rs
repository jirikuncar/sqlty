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
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use sqlty_sql::Pattern;

use sqlty_python::edit::{apply_edits, Edit};
use sqlty_python::locate::Queries;
use sqlty_python::rewriter::ImportStyle;
use sqruff_lib::core::config::{ConfigLoader, FluffConfig, Value};
use sqruff_lib::core::linter::core::Linter;
use sqruff_lib::core::linter::linted_file::LintedFile;

static PLACEHOLDER: Pattern = Pattern::new(r"%(?:\([^)]*\))?[sbt]|%%|\?|\{\w*\}");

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
    with_linter(dialect, Mode::Format, project, |linting, _| {
        format_with(&linting.linter, source, style)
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
    with_linter(dialect, Mode::Lint, project, |linting, origin| {
        lint_with(linting, source, style, origin)
    })
}

fn lint_with(linting: &Linting, source: &str, style: &ImportStyle, origin: &str) -> Vec<Finding> {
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
        let remembered = linting.remembered.borrow_mut().take(&query.text);
        let linted = remembered.unwrap_or_else(|| lint_query(&linting.linter, &query.text));
        linting
            .remembered
            .borrow_mut()
            .keep(&query.text, Rc::clone(&linted));
        found.extend(linted.iter().filter_map(|violation| {
            let start = query.source_offset(violation.span.start);
            let end = query.source_offset(violation.span.end);
            start.zip(end).map(|(start, end)| Finding {
                code: violation.code,
                message: format!("{} ({origin})", violation.message),
                span: start..end,
                query_start: literals[0].start,
            })
        }));
    }
    found
}

struct Violation {
    code: &'static str,
    message: String,
    span: Range<usize>,
}

fn lint_query(linter: &Linter, text: &str) -> Rc<[Violation]> {
    let protected = PLACEHOLDER
        .on(text)
        .replace_all(text, |found: &regex::Captures| "p".repeat(found[0].len()));
    let placeholders: Vec<_> = PLACEHOLDER
        .on(text)
        .find_iter(text)
        .map(|m| m.range())
        .collect();
    let linted = sqruff(linter, &protected, false);
    linted
        .iter()
        .flat_map(LintedFile::violations)
        .filter(|violation| {
            let slice = &violation.source_slice;
            !placeholders.iter().any(|placeholder| {
                placeholder.start < slice.end.max(slice.start + 1) && slice.start < placeholder.end
            })
        })
        .map(|violation| Violation {
            code: violation.rule_code(),
            message: violation.desc().to_string(),
            span: violation.source_slice.clone(),
        })
        .collect()
}

const REMEMBERED: usize = 2048;
const REMEMBERED_BYTES: usize = 8 * 1024;

#[derive(Default)]
struct Remembered {
    current: HashMap<String, Rc<[Violation]>>,
    previous: HashMap<String, Rc<[Violation]>>,
}

impl Remembered {
    fn take(&mut self, text: &str) -> Option<Rc<[Violation]>> {
        self.current
            .remove(text)
            .or_else(|| self.previous.remove(text))
    }

    fn keep(&mut self, text: &str, linted: Rc<[Violation]>) {
        if text.len() > REMEMBERED_BYTES {
            return;
        }
        if self.current.len() == REMEMBERED {
            self.previous = std::mem::take(&mut self.current);
        }
        self.current.insert(text.to_string(), linted);
    }
}

struct Linting {
    linter: Linter,
    remembered: RefCell<Remembered>,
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
    let protected = PLACEHOLDER
        .on(&dedented)
        .replace_all(&dedented, |found: &regex::Captures| {
            values.push(found[0].to_string());
            format!("__sqlty_{}__", values.len() - 1)
        });
    let clean = sqruff(linter, &format!("{protected}\n"), false)
        .is_some_and(|linted| linted.violations().is_empty());
    let fixed = if clean {
        protected.into_owned()
    } else {
        sqruff(linter, &protected, true)?.fix_string()
    };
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
    f: impl FnOnce(&Linting, &str) -> T,
) -> T {
    type Key = (String, Mode, Option<PathBuf>);
    thread_local! {
        static LINTERS: RefCell<HashMap<Key, Rc<Linting>>> = RefCell::default();
    }
    let loaded = project.map(|project| loaded(dialect, mode, project));
    let configured = loaded.as_ref().filter(|loaded| loaded.config.is_some());
    let key = (
        dialect.to_string(),
        mode,
        configured.and(project).map(Path::to_path_buf),
    );
    let linter = LINTERS.with_borrow_mut(|linters| {
        Rc::clone(linters.entry(key).or_insert_with(|| {
            let config = configured
                .and_then(|loaded| loaded.config.clone())
                .unwrap_or_else(|| config(dialect, mode));
            Rc::new(Linting {
                linter: linter(config),
                remembered: RefCell::default(),
            })
        }))
    });
    let mut source = sqruff_dialect(dialect).to_string();
    if let Some(loaded) = &loaded {
        for file in &loaded.described.files {
            source = format!("{source}, {file}");
        }
    }
    f(&linter, &source)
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

/// The sqruff configuration the `sqruff` rule runs with in `project`, for `dialect`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configuration {
    /// The files it is read from, such as `.sqruff`; none for sqruff's defaults.
    pub files: Vec<String>,
    /// The rules the lint selects.
    pub rules: String,
    /// The rules the lint leaves out, layout among them.
    pub exclude_rules: String,
}

/// The sqruff configuration of `project` the `sqruff` rule runs with for `dialect`.
///
/// ```
/// let found = sqlty_format::configuration("postgres", None);
/// assert_eq!((found.rules.as_str(), found.exclude_rules.as_str()), ("core", "layout"));
/// ```
pub fn configuration(dialect: &str, project: Option<&Path>) -> Configuration {
    match project {
        Some(project) => loaded(dialect, Mode::Lint, project).described.clone(),
        None => Configuration {
            files: Vec::new(),
            rules: "core".to_string(),
            exclude_rules: "layout".to_string(),
        },
    }
}

struct Loaded {
    config: Option<FluffConfig>,
    described: Configuration,
    warnings: Vec<String>,
}

const FILES: [&str; 5] = [
    ".sqlfluff",
    ".sqruff",
    ".sqruff.ini",
    "pyproject.toml",
    "sqruff.toml",
];

type Projects = HashMap<PathBuf, HashMap<(String, Mode), Arc<Loaded>>>;

static LOADED: LazyLock<Mutex<Projects>> = LazyLock::new(Mutex::default);

fn loaded(dialect: &str, mode: Mode, project: &Path) -> Arc<Loaded> {
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(
        loaded
            .entry(project.to_path_buf())
            .or_default()
            .entry((dialect.to_string(), mode))
            .or_insert_with(|| Arc::new(read_config(dialect, mode, project))),
    )
}

fn defaults(dialect: &str, warning: String) -> Loaded {
    Loaded {
        config: None,
        described: configuration(dialect, None),
        warnings: vec![warning],
    }
}

/// What sqlty ignored of the sqruff configuration of `project` it has read for `dialect`,
/// or why it could not read it.
pub fn warnings(dialect: &str, project: &Path) -> Vec<String> {
    let loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    let mut warnings: Vec<String> = (loaded.get(project).into_iter().flatten())
        .filter(|((read, _), _)| read == dialect)
        .flat_map(|(_, loaded)| loaded.warnings.iter().cloned())
        .collect();
    warnings.sort();
    warnings.dedup();
    warnings
}

#[expect(
    clippy::expect_used,
    reason = "the files were read one by one, and sqruff nests every key under a section"
)]
fn read_config(dialect: &str, mode: Mode, project: &Path) -> Loaded {
    let mut described = configuration(dialect, None);
    let mut dialect_from = project.to_path_buf();
    for name in FILES {
        let path = project.join(name);
        match ConfigLoader.try_load_config_at_path(&path) {
            Ok(found) if found.is_empty() => {}
            Ok(found) => {
                if found
                    .get("core")
                    .and_then(|core| core.as_map()?.get("dialect"))
                    .is_some()
                {
                    dialect_from = path;
                }
                described.files.push(name.to_string());
            }
            Err(error) => {
                let path = path.display();
                return defaults(
                    dialect,
                    format!("{path}: sqruff cannot read it, so its defaults apply: {error}"),
                );
            }
        }
    }
    if described.files.is_empty() {
        return Loaded {
            config: None,
            described,
            warnings: Vec::new(),
        };
    }
    let mut raw = ConfigLoader
        .try_load_config_at_path(project)
        .expect("each of the files was read on its own");
    let core = raw
        .entry("core".to_string())
        .or_insert_with(|| Value::Map(Default::default()))
        .as_map_mut()
        .expect("sqruff reads `[sqruff]` keys into the `core` map");
    let sqruff_dialect = sqruff_dialect(dialect);
    let ignored = core
        .get("dialect")
        .and_then(Value::as_string)
        .filter(|set| *set != sqruff_dialect)
        .map(|set| {
            format!(
                "{}: sqruff dialect = {set} is ignored; queries are linted as \
                 {sqruff_dialect}, the dialect of their database",
                dialect_from.display()
            )
        });
    let string = |text: &str| Value::String(text.into());
    core.insert("dialect".to_string(), string(sqruff_dialect));
    core.insert("templater".to_string(), string("raw"));
    let listed = |value: Option<&Value>| match value {
        Some(Value::String(rules)) => rules.to_string(),
        Some(Value::Array(rules)) => rules
            .iter()
            .filter_map(Value::as_string)
            .collect::<Vec<_>>()
            .join(","),
        _ => String::new(),
    };
    let excluded = [listed(core.get("exclude_rules")).as_str(), "layout"]
        .join(",")
        .trim_start_matches(',')
        .to_string();
    let rules = listed(core.get("rules"));
    if !rules.is_empty() {
        described.rules = rules;
    }
    described.exclude_rules = excluded.clone();
    match mode {
        Mode::Lint => core.insert("exclude_rules".to_string(), string(&excluded)),
        Mode::Format => core.insert("rules".to_string(), string("layout")),
    };
    let built = catch_unwind(|| {
        let config = FluffConfig::new(raw, None, None);
        linter(config.clone()).rules().ok().map(|_| config)
    });
    let Some(config) = built.ok().flatten() else {
        return defaults(
            dialect,
            format!(
                "{}: sqruff cannot build its rules from the configuration, so its defaults apply",
                project.display()
            ),
        );
    };
    Loaded {
        config: Some(config),
        described,
        warnings: ignored.into_iter().collect(),
    }
}

fn sqruff_dialect(dialect: &str) -> &str {
    match dialect {
        "cockroachdb" => "postgres",
        "generic" => "ansi",
        "mssql" => "tsql",
        "spark" => "sparksql",
        other => other,
    }
}
