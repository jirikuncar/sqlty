//! `# sqlty: ignore` comments, and the diagnostics they suppress; `-- sqlty: ignore` in
//! `.sql` files.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use ruff_python_ast::token::TokenKind;
use ruff_python_parser::{lexer, Mode};

use crate::chars::is_word;
use crate::diagnostic::{Diagnostic, Reported};
use crate::edit::{apply_edits, Edit};
use crate::lines::Lines;
use crate::rules::{Rule, RuleConfig};
use crate::types::symbols::Source;
use sqlty_sql::highlight::Highlight;

/// A `# sqlty: ignore` or `# sqlty: ignore[rule, ...]` comment, or `-- sqlty: ignore` in a
/// `.sql` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ignore {
    /// The 1-based line it is on.
    pub line: usize,
    /// The first line whose diagnostics it suppresses: `line`, or for a `--` comment alone on
    /// its line the next one that is not a comment.
    pub covers: usize,
    /// The last line it suppresses: `covers`, or the last line of the statement that starts
    /// on `covers` when the comment is alone on its line above it.
    pub through: usize,
    /// The rules it names; `None` suppresses every rule.
    pub rules: Option<Vec<String>>,
    /// The byte offsets of the comment.
    pub span: (usize, usize),
}

fn blank(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

fn rules_of(comment: &str) -> Option<Option<Vec<String>>> {
    static IGNORE: LazyLock<Regex> = LazyLock::new(|| {
        sqlty_sql::regex(r"^#[\s\x1c-\x1f]*sqlty:[\s\x1c-\x1f]*ignore(?:\[([^\]]*)\])?")
    });
    let found = IGNORE.captures(comment)?;
    let Some(names) = found.get(1) else {
        let rest = &comment[found.get(0)?.end()..];
        return (!rest.chars().next().is_some_and(is_word)).then_some(None);
    };
    Some(Some(
        names
            .as_str()
            .split(',')
            .map(|name| name.trim_matches(blank))
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect(),
    ))
}

/// The ignore comments of `source`, in order; a line has at most one.
pub fn ignores(source: &Source) -> Vec<Ignore> {
    let text = &*source.text;
    if !text.contains("sqlty:") {
        return Vec::new();
    }
    source
        .comments
        .iter()
        .filter_map(|&range| {
            let line = source.line(range.start());
            Some(Ignore {
                line,
                covers: line,
                through: line,
                rules: rules_of(&text[range])?,
                span: (range.start().to_usize(), range.end().to_usize()),
            })
        })
        .collect()
}

/// The ignore comments of a source that does not parse, in order: every comment the lexer
/// finds, past what does not lex, so an edit that breaks one line keeps the others.
pub fn unparsed_ignores(text: &str) -> Vec<Ignore> {
    if !text.contains("sqlty:") {
        return Vec::new();
    }
    let lines = Lines::new(text);
    let mut tokens = lexer::lex(text, Mode::Module);
    let mut found: Vec<Ignore> = Vec::new();
    loop {
        match tokens.next_token() {
            TokenKind::EndOfFile => return found,
            TokenKind::Comment => {
                let range = tokens.current_range();
                if let Some(rules) = rules_of(&text[range]) {
                    let line = lines.line(range.start().to_usize());
                    found.push(Ignore {
                        line,
                        covers: line,
                        through: line,
                        rules,
                        span: (range.start().to_usize(), range.end().to_usize()),
                    });
                }
            }
            _ => {}
        }
    }
}

/// The `-- sqlty: ignore` comments of a `.sql` file, the first of each line. One alone on its
/// line covers the next line that is not a comment (`--`, or wholly `/* ... */`), through the
/// last line of the one of `statements` (byte ranges) that starts there; a blank line or the
/// end of the file first leaves it covering its own line, where it suppresses nothing. Lines
/// end at `\n`, `\r\n` or `\r`, as the diagnostics of queries and migrations count them.
/// Strings and dollar quotes are not lexed: a line in one that spells the comment counts.
pub fn sql_ignores(text: &str, statements: &[Range<usize>]) -> Vec<Ignore> {
    #[expect(clippy::expect_used, reason = "the pattern is written here")]
    static IGNORE: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
        regex::bytes::Regex::new(r"(?-u)--\s*sqlty:\s*ignore\b(?:\[([^\]\r\n]*)\])?")
            .expect("a valid pattern")
    });
    if !text.contains("sqlty:") {
        return Vec::new();
    }
    let mut found: Vec<Ignore> = Vec::new();
    let mut waiting: Vec<usize> = Vec::new();
    let mut last_lines = None;
    let lines = Lines::new(text);
    for (line, range) in lines.rows(text) {
        let row_start = range.start;
        let row = &text.as_bytes()[range];
        if let Some(matched) = IGNORE.captures(row) {
            let whole = matched.get_match();
            let alone = row[..whole.start()].iter().all(u8::is_ascii_whitespace);
            found.push(Ignore {
                line,
                covers: line,
                through: line,
                rules: matched.get(1).map(|names| {
                    String::from_utf8_lossy(names.as_bytes())
                        .split(',')
                        .map(|name| name.trim_matches(blank))
                        .filter(|name| !name.is_empty())
                        .map(str::to_string)
                        .collect()
                }),
                span: (row_start + whole.start(), row_start + whole.end()),
            });
            if alone {
                waiting.push(found.len() - 1);
                continue;
            }
        }
        let row = row.trim_ascii();
        if row.is_empty() {
            waiting.clear();
        } else if !is_comment(row) && !waiting.is_empty() {
            let through = last_lines
                .get_or_insert_with(|| statement_ends(&lines, statements))
                .get(&line)
                .map_or(line, |&last| last.max(line));
            for index in waiting.drain(..) {
                found[index].covers = line;
                found[index].through = through;
            }
        }
    }
    found
}

fn is_comment(row: &[u8]) -> bool {
    row.starts_with(b"--")
        || row.strip_prefix(b"/*").is_some_and(|rest| {
            rest.windows(2).position(|pair| pair == b"*/") == Some(rest.len().wrapping_sub(2))
        })
}

fn statement_ends(lines: &Lines, statements: &[Range<usize>]) -> HashMap<usize, usize> {
    let mut last: HashMap<usize, usize> = HashMap::new();
    for statement in statements {
        let first = lines.line(statement.start);
        let end = lines.line(statement.end.saturating_sub(1).max(statement.start));
        let entry = last.entry(first).or_insert(end);
        *entry = (*entry).max(end);
    }
    last
}

/// What `fix_source` leaves alone, by line: the rules of each ignore comment (`None`: every
/// rule), and `stale-rewrite` on each line of a helper call whose strings need no `SQL[T]`.
pub fn suppressed(
    ignores: &[Ignore],
    typed: impl IntoIterator<Item = (usize, usize)>,
) -> crate::rewriter::Suppressed {
    let mut found: crate::rewriter::Suppressed = ignores
        .iter()
        .map(|ignore| (ignore.line, ignore.rules.clone()))
        .collect();
    for (first, last) in typed {
        for line in first..=last {
            if let Some(named) = found
                .entry(line)
                .or_insert_with(|| Some(Vec::new()))
                .as_mut()
            {
                named.push(Rule::StaleRewrite.name().to_string());
            }
        }
    }
    found
}

/// `diagnostics` without those a comment covering their line suppresses, then an
/// `unused-ignore` for each comment, or rule of one, that suppresses nothing; unchanged when
/// one of them is an `internal-error`.
pub fn apply(ignores: &[Ignore], diagnostics: Vec<Reported>, rules: &RuleConfig) -> Vec<Reported> {
    apply_marked(ignores, diagnostics, rules, "#")
}

/// [`apply`] for a `.sql` file, whose comments start with `--`.
pub fn apply_sql(
    ignores: &[Ignore],
    diagnostics: Vec<Diagnostic>,
    rules: &RuleConfig,
) -> Vec<Diagnostic> {
    let reported = diagnostics
        .into_iter()
        .map(|diagnostic| Reported {
            diagnostic,
            redundant: None,
        })
        .collect();
    apply_marked(ignores, reported, rules, "--")
        .into_iter()
        .map(|reported| reported.diagnostic)
        .collect()
}

fn apply_marked(
    ignores: &[Ignore],
    diagnostics: Vec<Reported>,
    rules: &RuleConfig,
    marker: &str,
) -> Vec<Reported> {
    let crashed = |reported: &Reported| reported.diagnostic.rule == Rule::InternalError;
    if ignores.is_empty() || diagnostics.iter().any(crashed) {
        return diagnostics;
    }
    let mut ranges: HashMap<(usize, usize), Vec<&Ignore>> = HashMap::new();
    for ignore in ignores {
        let range = (ignore.covers, ignore.through);
        ranges.entry(range).or_default().push(ignore);
    }
    let mut covering: HashMap<usize, Vec<&[&Ignore]>> = HashMap::new();
    for (&(first, last), group) in &ranges {
        for line in first..=last {
            covering.entry(line).or_default().push(group);
        }
    }
    let mut kept = Vec::new();
    let mut used: HashSet<(usize, Option<&str>)> = HashSet::new();
    for reported in diagnostics {
        let rule = reported.diagnostic.rule.name();
        let first_naming = |group: &&[&Ignore]| {
            group.iter().find_map(|ignore| match &ignore.rules {
                None => Some((ignore.line, None)),
                Some(names) => names
                    .iter()
                    .any(|name| name == rule)
                    .then_some((ignore.line, Some(rule))),
            })
        };
        let found = covering
            .get(&reported.diagnostic.line)
            .into_iter()
            .flatten()
            .filter_map(first_naming)
            .min_by_key(|&(line, _)| line);
        match found {
            Some(key) => {
                used.insert(key);
            }
            None => kept.push(reported),
        }
    }
    if rules.is_enabled(Rule::UnusedIgnore) {
        let severity = rules.severity(Rule::UnusedIgnore);
        for ignore in ignores {
            let unused: Vec<Option<&str>> = match &ignore.rules {
                None => (!used.contains(&(ignore.line, None)))
                    .then_some(None)
                    .into_iter()
                    .collect(),
                Some(names) => names
                    .iter()
                    .map(|name| Some(name.as_str()))
                    .filter(|name| !used.contains(&(ignore.line, *name)))
                    .collect(),
            };
            for name in unused {
                let written = match name {
                    None => format!("{marker} sqlty: ignore"),
                    Some(name) => format!("{marker} sqlty: ignore[{name}]"),
                };
                kept.push(Reported {
                    diagnostic: Diagnostic {
                        rule: Rule::UnusedIgnore,
                        message: format!("'{written}' suppresses no diagnostic"),
                        severity,
                        line: ignore.line,
                        span: ignore.span.0..ignore.span.1,
                        fix: Vec::new(),
                        related: Vec::new(),
                    },
                    redundant: None,
                });
            }
        }
    }
    kept
}

static TYPE_COMMENT: LazyLock<Regex> = LazyLock::new(|| sqlty_sql::regex(r"^#\s*type:"));

/// What the `// sqlty: ignore` comments of a Go file suppress of the `found` findings of a
/// host that checks Go itself, each `(line, rule name)`: the indexes of those it keeps, in
/// order, and an `unused-ignore` for each comment, or rule of one, that suppresses nothing,
/// its `span` the index of the comment in `comments`. Each comment is `(line, text)`, its
/// text with the `//`; a finding of a rule sqlty does not know is kept.
pub fn apply_go(
    comments: &[(usize, &str)],
    found: &[(usize, &str)],
    rules: &RuleConfig,
) -> (Vec<usize>, Vec<Diagnostic>) {
    let ignores: Vec<Ignore> = comments
        .iter()
        .enumerate()
        .filter_map(|(index, &(line, text))| {
            Some(Ignore {
                line,
                covers: line,
                through: line,
                rules: rules_of(&format!("#{}", text.strip_prefix("//")?))?,
                span: (index, index + 1),
            })
        })
        .collect();
    let named = |name: &str| Rule::ALL.iter().copied().find(|rule| rule.name() == name);
    let mut kept = Vec::new();
    let mut reported = Vec::new();
    for (index, &(line, name)) in found.iter().enumerate() {
        let Some(rule) = named(name) else {
            kept.push(index);
            continue;
        };
        reported.push(Reported {
            diagnostic: Diagnostic {
                rule,
                message: String::new(),
                severity: rules.severity(rule),
                line,
                span: index..index,
                fix: Vec::new(),
                related: Vec::new(),
            },
            redundant: None,
        });
    }
    let mut unused = Vec::new();
    for reported in apply_marked(&ignores, reported, rules, "//") {
        match reported.diagnostic.rule {
            Rule::UnusedIgnore => unused.push(reported.diagnostic),
            _ => kept.push(reported.diagnostic.span.start),
        }
    }
    kept.sort_unstable();
    (kept, unused)
}

/// `text` with an ignore comment naming `rules` on each of their lines, as [`IgnoreLines`]
/// writes it; the lines no comment can go on are returned instead.
pub fn add_ignores(
    text: &str,
    rules: &BTreeMap<usize, BTreeSet<&str>>,
    sql: bool,
) -> (String, Vec<usize>) {
    let lines = IgnoreLines::new(text, sql);
    let mut edits = Vec::new();
    let mut skipped = Vec::new();
    for (&line, names) in rules {
        match lines.ignore(line, names) {
            Some(edit) => edits.push(edit),
            None => skipped.push(line),
        }
    }
    (apply_edits(text, edits).0, skipped)
}

/// Where ignore comments go in a text, read once for any number of them.
pub struct IgnoreLines<'t> {
    text: &'t str,
    sql: bool,
    lines: Lines,
    comments: HashMap<usize, Range<usize>>,
    inside: HashSet<usize>,
}

impl<'t> IgnoreLines<'t> {
    /// The lines of `text`: a `.sql` file, whose comments are `--`, or a Python module.
    pub fn new(text: &'t str, sql: bool) -> Self {
        let mut found = Self {
            text,
            sql,
            lines: Lines::new(text),
            comments: HashMap::new(),
            inside: HashSet::new(),
        };
        match sql {
            true => found.read_sql(),
            false => found.read_python(),
        }
        found
    }

    fn read_sql(&mut self) {
        let mut comments: Vec<Range<usize>> = Vec::new();
        for (range, kind) in sqlty_sql::highlight::highlight(self.text, "postgres", None) {
            if matches!(kind, Highlight::String | Highlight::Comment) {
                self.inside
                    .extend(self.lines.line(range.start)..self.lines.line(range.end));
            }
            if kind == Highlight::Comment {
                comments.push(range);
            }
        }
        let mut comments = comments.into_iter().peekable();
        for ignore in sql_ignores(self.text, &[]) {
            let (start, end) = ignore.span;
            while comments.next_if(|comment| comment.end <= start).is_some() {}
            match comments
                .peek()
                .is_some_and(|comment| comment.start <= start)
            {
                true => {
                    self.comments.insert(ignore.line, start..end);
                }
                false => {
                    self.inside.insert(ignore.line);
                }
            }
        }
    }

    fn read_python(&mut self) {
        let mut tokens = lexer::lex(self.text, Mode::Module);
        loop {
            let kind = tokens.next_token();
            let range = tokens.current_range();
            let (start, end) = (range.start().to_usize(), range.end().to_usize());
            match kind {
                TokenKind::EndOfFile => break,
                TokenKind::Comment => {
                    self.comments.insert(self.lines.line(start), start..end);
                }
                TokenKind::String | TokenKind::FStringMiddle | TokenKind::TStringMiddle => {
                    self.inside
                        .extend(self.lines.line(start)..self.lines.line(end));
                }
                _ => {}
            }
        }
    }

    /// The edit that ignores the rules `names` on `line`: merged into the line's
    /// `sqlty: ignore[...]`, put before another comment, or appended. `None` where no
    /// comment can go: inside a multi-line string or comment, on a line ended by `\` in
    /// Python, beside a `# type:` comment, which type checkers read only at the start of a
    /// comment, or after SQL that spells an ignore comment, the one read for the line.
    pub fn ignore(&self, line: usize, names: &BTreeSet<&str>) -> Option<Edit> {
        let (text, sql) = (self.text, self.sql);
        let marker = if sql { "--" } else { "#" };
        let row = self.lines.start(line, text.len())..self.lines.start(line + 1, text.len());
        let body = text[row.clone()].trim_end_matches(['\n', '\r']);
        let comment = (self.comments.get(&line)).map(|span| (span, &text[span.clone()]));
        let continued = !sql && comment.is_none() && body.ends_with('\\');
        let typed = comment.is_some_and(|(_, written)| TYPE_COMMENT.is_match(written));
        if self.inside.contains(&line) || continued || typed {
            return None;
        }
        let Some((span, written)) = comment else {
            let at = row.start + body.len();
            return Some(Edit::new(at..at, format!("  {marker} {}", ignoring(names))));
        };
        let existing = match sql {
            true => sql_ignores(written, &[])
                .into_iter()
                .next()
                .map(|ignore| ignore.rules),
            false => rules_of(written),
        };
        Some(match existing {
            None => Edit::new(
                span.start..span.start,
                format!("{marker} {}  ", ignoring(names)),
            ),
            Some(None) => Edit::new(span.end..span.end, String::new()),
            Some(Some(named)) => {
                let mut all: BTreeSet<&str> = named.iter().map(String::as_str).collect();
                all.extend(names);
                let end = written.find(']').map_or(span.end, |at| span.start + at + 1);
                Edit::new(span.start..end, format!("{marker} {}", ignoring(&all)))
            }
        })
    }
}

fn ignoring(names: &BTreeSet<&str>) -> String {
    let joined = names.iter().copied().collect::<Vec<_>>().join(", ");
    format!("sqlty: ignore[{joined}]")
}
