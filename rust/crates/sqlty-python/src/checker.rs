//! Lint checker for SQL type issues in Python source code.
//!
//! Checks for:
//! - `stale-rewrite`: `--sql` strings not wrapped in `SQL[T](...)`
//! - `stale-type`: `SQL[T]` annotation doesn't match current inference
//! - `select-star`: `SELECT *` usage
//! - `select-star-no-schema`: `SELECT *` with no schema available
//! - `inline-sql-comment`: `"--sql SELECT ..."` (space) makes query a SQL comment
//! - `untyped-query`: `SQL[UNTYPED]` query has no inferable row type
//! - `fstring-skipped` / `tstring-skipped`: interpolated `--sql` strings are never rewritten
//! - `unchecked-query`: a `--sql` string that is not plain literals (raw, bytes, `SQL[T](q + x)`),
//!   unless the wrapper call is one of `any_calls`

use regex::Regex;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use crate::analyses::{Analyses, Analysis};
use crate::edit::Edit;
use crate::options::{Dialect, Options};
use crate::rewriter::{
    after_marker, decode_escapes, ends_marker_line, extract_string_content, import_edit,
    imported_names, marked_query, strip_line_break, type_modules, wrapper_imports, wraps,
    ImportStyle, Spelling,
};
use crate::rules::{Rule, RuleConfig, Severity, SQL_RULES};
use crate::scan::Scan;
use crate::tokens::{content, query_offset, Call};
use sqlty_sql::analyzer::{expand_star, parse, route, unknown_database, SchemaData};
use std::ops::Range;

/// `--sql SELECT ...`: a space after the marker, then the start of a SQL statement,
/// which makes the whole query a SQL comment. Each keyword needs what its statement
/// needs (`DELETE FROM`, `UPDATE t SET`, ...), so prose such as `"--sql delete me
/// later"` does not match.
const INLINE_SQL_COMMENT: &str = concat!(
    r"--sql[ \t]+(?i:",
    r"SELECT\s+[^\s;]",
    r"|WITH\s+(?:RECURSIVE\s+)?\w+[^;]*?\bAS\s*\(",
    r"|INSERT\s+INTO\b",
    r#"|UPDATE\s+[\w."]+(?:\s+(?:AS\s+)?\w+)?\s+SET\b"#,
    r"|DELETE\s+FROM\b",
    r"|VALUES\s*\(",
    r"|(?:CREATE|ALTER|DROP)\s+(?:(?:OR\s+REPLACE|TEMP|TEMPORARY|UNIQUE|MATERIALIZED)\s+)*",
    r"(?:TABLE|VIEW|INDEX|SCHEMA|SEQUENCE|FUNCTION|TYPE|EXTENSION|DATABASE|TRIGGER|PROCEDURE|ROLE)\b",
    r"|TRUNCATE\s+(?:TABLE\s+)?\w",
    r"|MERGE\s+INTO\b",
    r"|EXPLAIN\s+(?:(?:ANALYZE|VERBOSE)\s+)*(?:SELECT|WITH|INSERT|UPDATE|DELETE|VALUES)\b",
    r")"
);

/// String content starting with `INLINE_SQL_COMMENT`.
pub(crate) static INLINE_SQL_COMMENT_CONTENT: LazyLock<Regex> =
    LazyLock::new(|| sqlty_sql::regex(&format!("^{INLINE_SQL_COMMENT}")));

/// Plain strings opening with a `--sql` marker line, which MySQL and MariaDB reject:
/// they read `--` as a comment only before whitespace. Each with the literal's span and
/// the edit to `-- sql`.
fn mysql_markers(scan: &Scan) -> Vec<(Range<usize>, Edit)> {
    let source = scan.source();
    scan.plain_literals()
        .filter_map(|(start, end)| {
            let literal = &source[start..end];
            let marked = extract_string_content(literal).trim_start();
            marked
                .strip_prefix("--sql")
                .is_some_and(ends_marker_line)
                .then(|| {
                    let at = start + literal.find(marked).unwrap_or_default();
                    let edit = Edit::new(at..at + "--sql".len(), "-- sql");
                    (start..end, edit)
                })
        })
        .collect()
}

/// `"--sql SELECT ..."` to `"--sql\nSELECT ..."`: the escape replaces the space after the
/// marker of the string literal at `span`.
fn inline_comment_edit(source: &str, span: &Range<usize>) -> Edit {
    let literal = &source[span.clone()];
    let quoted = literal.trim_start_matches(['u', 'U']);
    let quote = QUOTES
        .into_iter()
        .find(|q| quoted.starts_with(q))
        .unwrap_or("\"");
    let at = span.end - quoted.len() + quote.len() + "--sql".len();
    Edit::new(at..at + 1, "\\n")
}

pub(crate) const QUOTES: [&str; 4] = ["\"\"\"", "'''", "\"", "'"];

/// A diagnostic result from checking source code.
#[derive(Debug)]
pub struct Diagnostic {
    /// The rule that fired.
    pub rule: Rule,
    /// What is wrong, for the user.
    pub message: String,
    /// How loudly the rule reports, as configured.
    pub severity: Severity,
    /// 1-based line of the source the diagnostic points at: where its call or string starts.
    pub line: usize,
    /// Byte range of what it is about: the row type, the query's strings, or the call.
    pub span: Range<usize>,
    /// The edits `sqlty check --fix` makes for it; empty when it has no fix.
    pub fix: Vec<Edit>,
    /// Other places it is about: the tables an ambiguous column is in.
    pub related: Vec<Related>,
}

/// A place of the source a [`Diagnostic`] points at besides its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Related {
    /// What is there, for the user.
    pub message: String,
    /// 1-based line of the source it starts on.
    pub line: usize,
    /// Its byte range in the source.
    pub span: Range<usize>,
}

/// Check Python source code for SQL type issues.
pub fn check_source(
    source: &str,
    options: &Options,
    rules: &RuleConfig,
    any_calls: &[usize],
) -> Vec<Diagnostic> {
    let scan = Scan::new(source, &options.style.wrapper_name);
    check_source_with(&scan, options, rules, any_calls, &Analyses::new(options))
}

/// [`check_source`] with [`add_fix_imports`], scanning `source` once.
pub fn check_source_with_imports(
    source: &str,
    options: &Options,
    rules: &RuleConfig,
    any_calls: &[usize],
) -> Vec<Diagnostic> {
    let scan = Scan::new(source, &options.style.wrapper_name);
    let mut diagnostics =
        check_source_with(&scan, options, rules, any_calls, &Analyses::new(options));
    add_fix_imports(&scan, source, options, &mut diagnostics);
    diagnostics
}

/// [`check_source`] of a scanned source, reading each query's analysis from `analyses`.
pub(crate) fn check_source_with(
    scan: &Scan<'_>,
    options: &Options,
    rules: &RuleConfig,
    any_calls: &[usize],
    analyses: &Analyses<'_>,
) -> Vec<Diagnostic> {
    let mut checker = Checker {
        scan,
        options,
        rules,
        any_calls: sorted(any_calls),
        diagnostics: Vec::new(),
        spelling: Spelling::of(scan),
        imported: imported_names(scan),
        analyses,
    };
    if options.dialect == Dialect::MySql {
        checker.mysql_markers();
    }
    if rules.is_enabled(Rule::StaleRewrite) {
        checker.stale_rewrites();
    }
    checker.unwrapped_strings();
    checker.wrapped_calls();
    checker.finish()
}

/// Adds to each fix the imports its new names need (the wrapper, `UNTYPED`, `datetime`, ...),
/// which [`fix_source`](crate::fixer::fix_source) adds once for all fixes: one fix applied
/// alone, as an editor's quick fix does, then leaves code that runs.
pub(crate) fn add_fix_imports(
    scan: &Scan<'_>,
    source: &str,
    options: &Options,
    diagnostics: &mut [Diagnostic],
) {
    if diagnostics.iter().all(|diag| diag.fix.is_empty()) {
        return;
    }
    let modules = type_modules(options);
    let mut by_head: HashMap<String, Option<Edit>> = HashMap::new();
    for diag in diagnostics {
        let heads: Vec<String> = match diag.rule {
            Rule::StaleRewrite => diag
                .fix
                .iter()
                .filter_map(|edit| edit.replacement.split_once('('))
                .map(|(head, _)| format!("{head}("))
                .collect(),
            Rule::StaleType | Rule::NarrowType | Rule::UntypedQuery => diag
                .fix
                .iter()
                .map(|edit| format!("[{}](", edit.replacement))
                .collect(),
            _ => continue,
        };
        let mut imports: Vec<Edit> = Vec::new();
        for head in heads {
            let edit = by_head.entry(head).or_insert_with_key(|head| {
                let lines = wrapper_imports(scan, &[head], &options.style, &modules);
                (!lines.is_empty()).then(|| import_edit(source, &lines))
            });
            if let Some(edit) = edit.as_ref().filter(|edit| !imports.contains(edit)) {
                imports.push(edit.clone());
            }
        }
        diag.fix.splice(0..0, imports);
    }
}

/// Where a diagnostic points: the line it is reported on, and the bytes it underlines.
struct At {
    line: usize,
    span: Range<usize>,
}

impl At {
    fn new(scan: &Scan, span: Range<usize>) -> Self {
        Self::at_line(scan.lines.line_at(span.start), span)
    }

    fn at_line(line: usize, span: Range<usize>) -> Self {
        Self { line, span }
    }
}

/// What the steps of [`check_source`] share: the scanned source, the settings and the
/// diagnostics found so far.
struct Checker<'a> {
    scan: &'a Scan<'a>,
    options: &'a Options<'a>,
    rules: &'a RuleConfig,
    /// Offsets of the calls whose `T` is `typing.Any`, ascending.
    any_calls: Vec<usize>,
    diagnostics: Vec<Diagnostic>,
    /// How the module can spell the row types it names.
    spelling: Spelling,
    /// `(binding, qualified name)` of the names the module imports.
    imported: Vec<(String, String)>,
    /// Each marked query's analysis, by its text, so no step parses a query twice.
    analyses: &'a Analyses<'a>,
}

impl Checker<'_> {
    /// The analysis of `query`, a [`marked_query`], computed the first time a step asks.
    fn analysis(&self, query: &str) -> Rc<Analysis> {
        self.analyses.of(query)
    }

    fn report(&mut self, rule: Rule, message: String, at: &At) {
        self.report_fix(rule, message, at, Vec::new());
    }

    fn report_fix(&mut self, rule: Rule, message: String, at: &At, fix: Vec<Edit>) {
        self.report_related(rule, message, at, fix, Vec::new());
    }

    fn report_related(
        &mut self,
        rule: Rule,
        message: String,
        at: &At,
        fix: Vec<Edit>,
        related: Vec<Related>,
    ) {
        if self.rules.is_enabled(rule) {
            self.diagnostics.push(Diagnostic {
                rule,
                message,
                severity: self.rules.severity(rule),
                line: at.line,
                span: at.span.clone(),
                fix,
                related,
            });
        }
    }

    /// Plain strings whose marker line MySQL reads as an expression.
    fn mysql_markers(&mut self) {
        for (span, edit) in mysql_markers(self.scan) {
            let at = At::new(self.scan, span);
            self.report_fix(
                Rule::MysqlSqlMarker,
                r#"MySQL reads "--sql" as an expression, not a comment; use "-- sql""#.to_string(),
                &at,
                vec![edit],
            );
        }
    }

    /// `--sql` strings that `rewrite` would wrap.
    fn stale_rewrites(&mut self) {
        let scan = self.scan;
        let edits = wraps(scan, self.options, &|_| false, &|content| {
            self.infer(content)
        });
        for edit in edits {
            let at = At::new(scan, edit.range.clone());
            self.report_fix(
                Rule::StaleRewrite,
                "Source has --sql strings that aren't wrapped in SQL[T]".to_string(),
                &at,
                vec![edit],
            );
        }
        if scan.sql_names.is_empty() {
            return;
        }
        let marker = if self.options.dialect == Dialect::MySql {
            "-- sql"
        } else {
            "--sql"
        };
        for group in scan.groups() {
            let Some((call, name_end)) = scan.bare_call(group) else {
                continue;
            };
            let content = scan.content(group);
            if !scan.is_plain(group) || after_marker(content.trim()).is_some() {
                continue;
            }
            let Some(row) = self.infer(&format!("{marker}\n{content}")) else {
                continue;
            };
            let source = scan.source();
            let literal = &source[group.start..];
            let quote = literal.find(['"', '\'']).unwrap_or_default();
            let triple = ["\"\"\"", "'''"]
                .iter()
                .any(|q| literal[quote..].starts_with(q));
            let open = group.start + quote + if triple { 3 } else { 1 };
            let fixed = format!(
                "{}[{}]{}{marker}\\n{}",
                &source[call.start..name_end],
                self.spelling.respell(row),
                &source[name_end..open],
                &source[open..call.end],
            );
            self.report_fix(
                Rule::StaleRewrite,
                "SQL(...) has no row type; it needs a --sql marker and SQL[T]".to_string(),
                &At::new(scan, call.clone()),
                vec![Edit::new(call, fixed)],
            );
        }
    }

    /// Strings outside any wrapper call: the ones `rewrite` skips, and `--sql SELECT`.
    fn unwrapped_strings(&mut self) {
        let scan = self.scan;
        for group in scan.groups() {
            let at = At {
                line: group.line,
                span: group.start..group.end,
            };
            let enclosing = scan.enclosing_call(group);
            if let Some(rule) = group.skipped {
                if !(rule == Rule::UncheckedQuery
                    && enclosing.is_some_and(|call| call.is_any(&self.any_calls)))
                {
                    let message = match scan.template_blocker(&group.tokens) {
                        Some(field) if rule == Rule::TstringSkipped => {
                            format!("t-string with --sql prefix skipped (the field {field} changes the SQL)")
                        }
                        _ => skipped_message(rule),
                    };
                    self.report(rule, message, &at);
                }
                continue;
            }
            if enclosing.is_some() || group.concatenated {
                continue;
            }
            let first = scan.tokens[group.tokens[0]].span.clone();
            let content = scan.content(group);
            // psycopg's `sql.SQL("... {} ...")` is a template its `.format()` fills; the
            // helper call that receives it checks the composed query.
            let template = content.contains('{') && composes(scan.source(), first.start);
            self.marker_and_syntax(&content, &at, &first, template);
            if let Some(query) = marked_query(&content).filter(|_| !template) {
                self.name_diagnostics(&query, &at, &scan.spans(group));
            }
        }
    }

    fn wrapped_calls(&mut self) {
        let scan = self.scan;
        for call in &scan.calls {
            self.wrapped_call(call);
        }
    }

    fn wrapped_call(&mut self, call: &Call) {
        let scan = self.scan;
        let line = scan.lines.line_at(call.span.start);
        let Some(sql_content) = call.content(scan.source()) else {
            self.unchecked_argument(call, &At::at_line(line, call.span.clone()));
            return;
        };
        let Some(query) = marked_query(&sql_content) else {
            return;
        };
        let strings = &call.strings;
        let at = At::at_line(line, strings[0].start..strings[strings.len() - 1].end);
        self.marker_and_syntax(&sql_content, &at, &strings[0], false);
        self.name_diagnostics(&query, &at, strings);
        self.select_star(call, &sql_content, &query, &at);
        let annotation = &scan.source()[call.annotation.clone()];
        let start = call.annotation.start + annotation.len() - annotation.trim_start().len();
        let end = call.annotation.start + annotation.trim_end().len();
        self.annotation(call, &sql_content, &query, &At::at_line(line, start..end));
    }

    /// `inline-sql-comment` and `unparsed-query` of marked string content, which starts in
    /// the literal at `first`; a `template` is not parsed.
    fn marker_and_syntax(
        &mut self,
        sql_content: &str,
        at: &At,
        first: &Range<usize>,
        template: bool,
    ) {
        if INLINE_SQL_COMMENT_CONTENT.is_match(sql_content) {
            let source = self.scan.source();
            let literal = &source[first.clone()];
            let plain = literal
                .trim_start_matches(['u', 'U'])
                .starts_with(['"', '\'']);
            let fix = (plain
                && INLINE_SQL_COMMENT_CONTENT.is_match(extract_string_content(literal)))
            .then(|| inline_comment_edit(source, first));
            self.report_fix(
                Rule::InlineSqlComment,
                INLINE_MESSAGE.to_string(),
                at,
                fix.into_iter().collect(),
            );
        }
        if let Some(message) = marked_query(sql_content)
            .and_then(|query| unknown_database(&query, self.options.schema))
        {
            self.report(Rule::UnknownDatabase, message, at);
        }
        if self.rules.is_enabled(Rule::UnparsedQuery) && !template {
            if let Some(error) =
                marked_query(sql_content).and_then(|sql| self.analysis(&sql).parsed.error())
            {
                self.report(Rule::UnparsedQuery, unparsed_message(&error), at);
            }
        }
    }

    /// `unchecked-query` for a call whose argument is not plain literals, unless it is
    /// interpolated (reported as a skipped f- or t-string) or opts out with `Any`.
    fn unchecked_argument(&mut self, call: &Call, at: &At) {
        let source = self.scan.source();
        let interpolated = call.strings.iter().any(|span| {
            source[span.clone()]
                .split(['"', '\''])
                .next()
                .is_some_and(|prefix| prefix.contains(['f', 'F', 't', 'T']))
        });
        if !interpolated
            && !call.is_any(&self.any_calls)
            && after_marker(&content(source, &call.strings)).is_some()
        {
            self.report(
                Rule::UncheckedQuery,
                skipped_message(Rule::UncheckedQuery),
                at,
            );
        }
    }

    /// Why a query has untyped columns (the `name` rules), at the name when the query
    /// knows where it is written in the `literals`, else at the query.
    fn name_diagnostics(&mut self, query: &str, at: &At, literals: &[Range<usize>]) {
        let enabled = self.rules.enabled().intersects(SQL_RULES);
        if !enabled {
            return;
        }
        let source = self.scan.source();
        let analysis = self.analysis(query);
        let locate = |span: &Range<usize>| {
            let start = query_offset(source, literals, span.start, false)?;
            Some(start..query_offset(source, literals, span.end, true)?)
        };
        for found in &analysis.diagnostics {
            if !self.rules.shows(found) {
                continue;
            }
            let name = found.span.as_ref().and_then(locate);
            let related = found
                .related
                .iter()
                .filter_map(|related| {
                    let span = locate(related.span.as_ref()?)?;
                    Some(Related {
                        message: related.message.clone(),
                        line: self.scan.lines.line_at(span.start),
                        span,
                    })
                })
                .collect();
            let name = name.map(|span| At::at_line(at.line, span));
            let fix = found
                .replacement
                .as_ref()
                .zip(found.span.as_ref().zip(name.as_ref()))
                .filter(|(replacement, (span, name))| {
                    let written = &source[name.span.clone()];
                    let quote = literals
                        .iter()
                        .find(|literal| literal.contains(&name.span.start))
                        .and_then(|literal| {
                            source[literal.clone()]
                                .trim_start_matches(|c: char| c.is_ascii_alphabetic())
                                .chars()
                                .next()
                        });
                    written == &query[(*span).clone()]
                        && !replacement.contains(['\\', '\n', '\r'])
                        && quote.is_some_and(|quote| !replacement.contains(quote))
                })
                .map(|(replacement, (_, name))| Edit::new(name.span.clone(), replacement.clone()));
            self.report_related(
                found.rule,
                found.message.clone(),
                name.as_ref().unwrap_or(at),
                fix.into_iter().collect(),
                related,
            );
        }
        if self.rules.is_enabled(Rule::RejectedQuery) {
            for message in self.analyses.param_conflicts(query) {
                self.report(Rule::RejectedQuery, message, at);
            }
        }
    }

    /// `select-star` and `select-star-no-schema`: a `*` or `t.*` that shapes the result.
    /// With a schema, a query in one literal is fixed by expanding the star.
    fn select_star(&mut self, call: &Call, sql_content: &str, query: &str, at: &At) {
        let stars = self.analysis(query).parsed.result_stars();
        let (dialect, schema) = route(query, self.options.dialect.name(), self.options.schema);
        let Some((rule, message)) = star_finding(stars, query, schema.is_some()) else {
            return;
        };
        let fix = match (rule, call.strings.as_slice(), schema) {
            (Rule::SelectStar, [span], Some(schema)) => {
                expanded_literal(self.scan.source(), span, sql_content, dialect, schema)
            }
            _ => None,
        };
        self.report_fix(rule, message, at, fix.into_iter().collect());
    }

    /// The row type of marked string content, from the name diagnostics' analysis when
    /// it ran.
    fn infer(&self, sql_content: &str) -> Option<String> {
        self.analysis(&marked_query(sql_content)?).row_type.clone()
    }

    /// Why a query has no row type, and what to do about it: the first name or construct
    /// the analyzer could not type, else the untyped columns.
    fn untyped_cause(&self, query: &str) -> String {
        let (_, schema) = route(query, self.options.dialect.name(), self.options.schema);
        let has_schema = schema.is_some_and(|schema| !schema.is_empty());
        let analysis = self.analysis(query);
        if let Some(diagnostic) = analysis.diagnostics.first() {
            let hint = match diagnostic.rule {
                Rule::UnknownFunction => "; cast its result, or declare the function in the schema",
                Rule::UnknownType => "; declare the type in the schema",
                Rule::UnsupportedSyntax => "; cast it to a type",
                _ => "",
            };
            return format!("{}{hint}", diagnostic.message);
        }
        let untyped: Vec<String> = analysis
            .columns
            .iter()
            .flatten()
            .filter(|column| column.python_type.is_none())
            .map(|column| format!("`{}`", column.name))
            .collect();
        let advice = if has_schema {
            "cast it to a type"
        } else {
            "add casts (for example id::INTEGER) or a schema"
        };
        match untyped.as_slice() {
            [] => advice.to_string(),
            [star] if star == "`*`" => "`*` is not expanded; add a schema".to_string(),
            [column] => format!("column {column} is untyped; {advice}"),
            columns => format!("columns {} are untyped; {advice}", columns.join(", ")),
        }
    }

    /// An inferred row type as the module spells it.
    fn spell(&self, row_type: String) -> String {
        unqualify(&self.spelling.respell(row_type), &self.imported)
    }

    /// `untyped-query`, `stale-type` and the literal rules, against the inferred row type.
    fn annotation(&mut self, call: &Call, sql_content: &str, query: &str, at: &At) {
        let written = call.row_type(self.scan.source());
        let annotated = without_none(written).unwrap_or(written);
        if annotated != written {
            let wrapper = if call.template { "SQLTemplate" } else { "SQL" };
            let source = &self.scan.source()[call.annotation.clone()];
            self.report_fix(
                Rule::OptionalRow,
                format!(
                    "{wrapper}[{written}] should be {wrapper}[{annotated}]: a row is never None"
                ),
                at,
                vec![Edit::new(
                    call.annotation.clone(),
                    source.replacen(written, annotated, 1),
                )],
            );
        }
        let wrapper = if call.template {
            self.options.style.template_name()
        } else {
            self.options.style.wrapper_name.clone()
        };
        let untyped_name = self.options.style.untyped_name();
        if annotated == untyped_name {
            let untyped = format!("{wrapper}[{untyped_name}]");
            // A `*` the schema cannot resolve infers no type, so none is guessed.
            let current = self.infer(sql_content).map(|current| self.spell(current));
            let message = match &current {
                Some(current) => {
                    format!("{untyped} can now be {wrapper}[{current}]; run sqlty check --fix")
                }
                None => format!(
                    "{untyped} has no inferable row type: {}",
                    self.untyped_cause(query)
                ),
            };
            let fix = current.map(|current| Edit::new(call.annotation.clone(), current));
            self.report_fix(Rule::UntypedQuery, message, at, fix.into_iter().collect());
            return;
        }

        if is_scalar(annotated) && self.rules.is_enabled(Rule::NarrowType) {
            if let Some(current) = self
                .infer(sql_content)
                .map(|current| self.spell(current))
                .filter(|current| current.starts_with("tuple["))
            {
                let wrapper = if call.template { "SQLTemplate" } else { "SQL" };
                self.report_fix(
                    Rule::NarrowType,
                    format!("{wrapper}[{annotated}] should be {wrapper}[{current}]: a row is never a single value"),
                    at,
                    vec![Edit::new(call.annotation.clone(), current)],
                );
            }
            return;
        }
        if let Some(form) = unchecked_form(annotated).filter(|_| !call.is_any(&self.any_calls)) {
            self.report(
                Rule::UncheckedRowType,
                unchecked_message(annotated, form),
                at,
            );
            return;
        }
        let literals = self.rules.is_enabled(Rule::LiteralMismatch)
            || self.rules.is_enabled(Rule::RedundantLiteral);
        if !(annotated.starts_with("tuple[")
            && (self.rules.is_enabled(Rule::StaleType)
                || self.rules.is_enabled(Rule::NarrowType)
                || literals))
        {
            return;
        }
        if let Some(inferred) = self.infer(sql_content) {
            let current = self.spell(inferred.clone());
            let spelled = spell_unions(annotated);
            let qualified = spell_unions(&qualify(annotated, &self.imported));
            if !refines_tuple(&spelled, &current) && !refines_tuple(&qualified, &inferred) {
                self.report_fix(
                    if admits_tuple(&spelled, &current) || admits_tuple(&qualified, &inferred) {
                        Rule::StaleType
                    } else {
                        Rule::NarrowType
                    },
                    format!(
                        "{}[{annotated}] should be {}[{current}]",
                        if call.template { "SQLTemplate" } else { "SQL" },
                        if call.template { "SQLTemplate" } else { "SQL" }
                    ),
                    at,
                    vec![Edit::new(call.annotation.clone(), current.clone())],
                );
            }
            for (rule, message) in literal_findings(&spelled, &current) {
                self.report(rule, message, at);
            }
        }
    }

    fn finish(mut self) -> Vec<Diagnostic> {
        self.diagnostics.sort_by_key(|d| d.line);
        // One report per line, rule and message, with the fixes of all of them.
        self.diagnostics.dedup_by(|later, kept| {
            let same =
                later.line == kept.line && later.rule == kept.rule && later.message == kept.message;
            if same {
                kept.fix.append(&mut later.fix);
            }
            same
        });
        self.diagnostics
    }
}

/// Whether the literal at `at` is the first argument of a psycopg `sql.SQL(...)` call.
fn composes(source: &str, at: usize) -> bool {
    source[..at]
        .trim_end()
        .strip_suffix('(')
        .is_some_and(|callee| callee.trim_end().ends_with(".SQL"))
}

/// The string literal at `span`, holding all of `content`, with its `*` expanded; `None`
/// when the expansion cannot be written back in the same quotes.
fn expanded_literal(
    source: &str,
    span: &Range<usize>,
    content: &str,
    dialect: &str,
    schema: &SchemaData,
) -> Option<Edit> {
    let literal = &source[span.clone()];
    let quoted = literal.trim_start_matches(['u', 'U']);
    let prefix = &literal[..literal.len() - quoted.len()];
    let quote = QUOTES
        .into_iter()
        .find(|q| quoted.starts_with(q))
        .unwrap_or("\"");
    let caps = SQL_PREFIX.captures(content)?;
    let (marker, query) = (&caps[1], &caps[2]);
    let quote_char = &quote[..1];
    if !query.contains('*') || query.contains('\\') || query.contains(quote_char) {
        return None;
    }
    let expanded = expand_star(query, dialect, Some(schema))?;
    if expanded.contains('\\')
        || expanded.contains(quote_char)
        || (quote.len() == 1 && expanded.contains('\n'))
    {
        return None;
    }
    Some(Edit::new(
        span.clone(),
        format!("{prefix}{quote}{marker}{expanded}{quote}"),
    ))
}

/// A `--sql` marker line at the start of string content.
static SQL_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    sqlty_sql::regex(
        r"(?s)^(\s*(?:--sql|-- sql)(?:[ \t]+sqlty:[ \t]*db=[\w-]+)?(?:\\r\\n|\\n|\r?\n))(.*)",
    )
});

const INLINE_MESSAGE: &str = r#""--sql SELECT ..." treats the query as a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix"#;

fn skipped_message(rule: Rule) -> String {
    match rule {
        Rule::TstringSkipped => {
            "t-string with --sql prefix skipped (raw t-strings are not read as queries)"
        }
        Rule::FstringSkipped => {
            "f-string with --sql prefix skipped (f-strings cannot be statically rewritten)"
        }
        _ => "--sql query is not plain string literals, so it is not checked or rewritten",
    }
    .to_string()
}

/// Message of `unparsed-query`, given sqlparser's error (see `analyzer::parse_error`).
pub(crate) fn unparsed_message(error: &str) -> String {
    format!("query does not parse: {error}")
}

/// What `sqlty check --statistics` counts a string as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKind {
    /// A query; the text is the marked query.
    Query,
    /// A string the rule skips; the text is empty.
    Skipped(Rule),
}

impl SiteKind {
    /// `query`, or the name of the rule that skips the string.
    pub fn name(self) -> &'static str {
        match self {
            SiteKind::Query => "query",
            SiteKind::Skipped(rule) => rule.name(),
        }
    }
}

/// `select-star` (with a schema) or `select-star-no-schema` for a query with a `*` or
/// `t.*` that shapes its result, naming the clauses; `None` without one.
///
/// Example:
/// ```
/// use sqlty_python::checker::select_star_finding;
/// use sqlty_python::rules::Rule;
///
/// let (rule, message) = select_star_finding("SELECT u.* FROM users u", "postgres", true).unwrap();
/// assert_eq!(rule, Rule::SelectStar);
/// assert_eq!(message, "SELECT u.* used — expand to explicit column list");
/// assert!(select_star_finding("SELECT count(*) FROM users", "postgres", true).is_none());
/// ```
pub fn select_star_finding(query: &str, dialect: &str, has_schema: bool) -> Option<(Rule, String)> {
    star_finding(parse(query, dialect).result_stars(), query, has_schema)
}

/// [`select_star_finding`] of the `stars` of `query`, `None` when it does not parse.
pub(crate) fn star_finding(
    stars: Option<Vec<String>>,
    query: &str,
    has_schema: bool,
) -> Option<(Rule, String)> {
    let stars = stars.unwrap_or_else(|| {
        // A query that doesn't parse falls back to the text.
        let upper = query.to_uppercase();
        if upper.contains("SELECT *") || upper.contains("SELECT\n*") {
            vec!["SELECT *".to_string()]
        } else {
            vec![]
        }
    });
    if stars.is_empty() {
        return None;
    }
    let stars = stars.join(" and ");
    Some(if has_schema {
        (
            Rule::SelectStar,
            format!("{stars} used — expand to explicit column list"),
        )
    } else {
        (
            Rule::SelectStarNoSchema,
            format!("{stars} used but no schema available"),
        )
    })
}

/// Each query `sqlty check` sees, as `(line, kind, text)` for `--statistics`.
pub fn query_sites(
    source: &str,
    style: &ImportStyle,
    any_calls: &[usize],
) -> Vec<(usize, SiteKind, String)> {
    let any_calls = sorted(any_calls);
    let scan = Scan::new(source, &style.wrapper_name);
    let mut sites = Vec::new();
    let mut skipped: Vec<usize> = Vec::new();
    for group in scan.groups() {
        let Some(rule) = group.skipped else { continue };
        skipped.push(group.start);
        if !(rule == Rule::UncheckedQuery
            && scan
                .enclosing_call(group)
                .is_some_and(|call| call.is_any(&any_calls)))
        {
            sites.push((group.line, SiteKind::Skipped(rule), String::new()));
        }
    }
    sites.extend(
        scan.marked_strings()
            .into_iter()
            .filter_map(|(line, strings, _)| {
                marked_query(&content(source, &strings)).map(|sql| (line, SiteKind::Query, sql))
            }),
    );
    for call in &scan.calls {
        if call.content(source).is_none()
            && after_marker(&content(source, &call.strings)).is_some()
            && !call.is_any(&any_calls)
            && !holds_start(&skipped, &call.span)
        {
            let line = scan.lines.line_at(call.span.start);
            sites.push((line, SiteKind::Skipped(Rule::UncheckedQuery), String::new()));
        }
    }
    sites.sort_by_key(|site| site.0);
    sites
}

/// `offsets`, ascending, for [`Call::is_any`].
fn sorted(offsets: &[usize]) -> Vec<usize> {
    let mut offsets = offsets.to_vec();
    offsets.sort_unstable();
    offsets
}

/// Whether one of `starts`, ascending, lies in `span`.
fn holds_start(starts: &[usize], span: &Range<usize>) -> bool {
    let first = starts.partition_point(|&start| start < span.start);
    starts.get(first).is_some_and(|&start| start < span.end)
}

/// `(line, annotation, query, annotation_span)` of a `{wrapper}[T](...)` call: see
/// [`wrapped_queries`].
pub type WrappedQuery = (usize, String, Option<String>, (usize, usize));

/// `(line, annotation, query, annotation_span)` for each `{wrapper}[T](...)` call; `query`
/// is the [`marked_query`] the module's other checks analyze when a line break follows the
/// marker, else the query after it; `None` unless the call holds
/// a marked string literal, and `annotation_span` holds the byte offsets of `T`.
pub(crate) fn wrapped_queries(scan: &Scan<'_>) -> Vec<WrappedQuery> {
    let source = scan.source();
    scan.calls
        .iter()
        .map(|call| {
            let query = call.content(source).and_then(|content| {
                let decoded = decode_escapes(&content);
                let rest = after_marker(&decoded)?;
                // The text the module's other checks analyze, so the analysis is shared;
                // a marker its query follows on the same line is read without it.
                Some(match strip_line_break(rest) {
                    Some(_) => format!("--sql{rest}"),
                    None => rest.trim().to_string(),
                })
            });
            (
                scan.lines.line_at(call.span.start),
                {
                    let written = call.row_type(source);
                    without_none(written).unwrap_or(written).to_string()
                },
                query,
                (call.annotation.start, call.annotation.end),
            )
        })
        .collect()
}

/// Whether `annotated` is a builtin scalar or collection, such as `int` or `list[str]`:
/// a driver returns each row as a tuple, a dict or an instance of a row class.
fn is_scalar(annotated: &str) -> bool {
    let members = split_top(annotated, '|');
    members.iter().any(|member| member.trim() != "None")
        && members.iter().all(|member| {
            let base = member.trim().split('[').next().unwrap_or_default();
            matches!(
                base.strip_prefix("typing.").unwrap_or(base),
                "None"
                    | "int"
                    | "str"
                    | "float"
                    | "bool"
                    | "bytes"
                    | "complex"
                    | "list"
                    | "set"
                    | "frozenset"
                    | "List"
                    | "Set"
                    | "FrozenSet"
            )
        })
}

/// The items of a `tuple[...]` type, split at its top-level commas.
fn tuple_items(ty: &str) -> Option<Vec<&str>> {
    let inner = ty.strip_prefix("tuple[")?.strip_suffix(']')?;
    let (mut items, mut depth, mut start) = (Vec::new(), 0i32, 0);
    for (i, byte) in inner.bytes().enumerate() {
        match byte {
            b'[' => depth += 1,
            b']' => depth -= 1,
            b',' if depth == 0 => {
                items.push(inner[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    items.push(inner[start..].trim());
    Some(items)
}

/// A member of a `Literal`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Lit {
    Str(String),
    Int(i64),
}

impl Lit {
    fn show(&self) -> String {
        match self {
            Lit::Str(text) => format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'")),
            Lit::Int(number) => number.to_string(),
        }
    }
}

/// `annotation` with the names bound by `imported` spelled as their qualified names,
/// as inferred row types spell them: `Decimal` is `decimal.Decimal` after
/// `from decimal import Decimal`.
fn qualify(annotation: &str, imported: &[(String, String)]) -> String {
    rename(annotation, |name| {
        let (head, rest) = name.find('.').map_or((name, ""), |dot| name.split_at(dot));
        let (_, qualified) = imported.iter().find(|(binding, _)| binding == head)?;
        Some(format!("{qualified}{rest}"))
    })
}

/// `row_type` with the qualified names of `imported` spelled as the module binds them:
/// `decimal.Decimal` is `Decimal` after `from decimal import Decimal`. `typing` names
/// stay qualified, as `rewrite` writes them.
fn unqualify(row_type: &str, imported: &[(String, String)]) -> String {
    rename(row_type, |name| {
        let (binding, _) = imported.iter().find(|(_, qualified)| {
            qualified == name && qualified.contains('.') && !qualified.starts_with("typing.")
        })?;
        Some(binding.clone())
    })
}

/// `text` with each dotted name outside quotes replaced by what `renamed` gives for it.
fn rename(text: &str, renamed: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if matches!(c, '\'' | '"') {
            let mut end = text.len();
            while let Some((i, next)) = chars.next() {
                if next == '\\' {
                    chars.next();
                } else if next == c {
                    end = i + 1;
                    break;
                }
            }
            out.push_str(&text[start..end]);
        } else if c.is_alphabetic() || c == '_' {
            let mut end = text.len();
            while let Some(&(i, next)) = chars.peek() {
                if !(next.is_alphanumeric() || next == '_' || next == '.') {
                    end = i;
                    break;
                }
                chars.next();
            }
            let name = &text[start..end];
            out.push_str(&renamed(name).unwrap_or_else(|| name.to_string()));
        } else {
            out.push(c);
        }
    }
    out
}

/// What makes `row_type` a form sqlty cannot check against a query: `"a union"` or `"Annotated"`.
pub(crate) fn unchecked_form(row_type: &str) -> Option<&'static str> {
    let bare = row_type.strip_prefix("typing.").unwrap_or(row_type);
    if split_top(row_type, '|').len() > 1 || bare.starts_with("Union[") {
        Some("a union")
    } else if bare.starts_with("Annotated[") {
        Some("Annotated")
    } else {
        None
    }
}

/// The `unchecked-row-type` message for the row type `written`, of the [`unchecked_form`] `form`.
pub(crate) fn unchecked_message(written: &str, form: &str) -> String {
    format!("row type {written} is {form}, which sqlty cannot check against the query")
}

/// `X` of a row type `X | None`, `None | X`, `Optional[X]` or `Union[X, None]`.
pub(crate) fn without_none(row_type: &str) -> Option<&str> {
    let top = split_top(row_type, '|');
    let bare = row_type.strip_prefix("typing.").unwrap_or(row_type);
    let bare = if top.len() == 1 { bare } else { "" };
    if let Some(inner) = bare
        .strip_prefix("Optional[")
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return Some(inner.trim());
    }
    let (members, sep) = match bare
        .strip_prefix("Union[")
        .and_then(|rest| rest.strip_suffix(']'))
    {
        Some(inner) => (split_top(inner, ','), ','),
        None => (top, '|'),
    };
    let [first, .., last] = members.as_slice() else {
        return None;
    };
    let kept = if *last == "None" {
        &members[..members.len() - 1]
    } else if *first == "None" {
        &members[1..]
    } else {
        return None;
    };
    if kept.contains(&"None") || (sep == ',' && kept.len() > 1) {
        return None;
    }
    let (head, tail) = (kept[0], kept[kept.len() - 1]);
    let offset = |member: &str| member.as_ptr() as usize - row_type.as_ptr() as usize;
    Some(&row_type[offset(head)..offset(tail) + tail.len()])
}

/// `text` split at `sep` outside brackets and quotes.
fn split_top(text: &str, sep: char) -> Vec<&str> {
    let (mut parts, mut depth, mut quote, mut start) = (Vec::new(), 0i32, None, 0);
    let mut escaped = false;
    for (at, ch) in text.char_indices() {
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == open {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '[' => depth += 1,
            ']' => depth -= 1,
            c if c == sep && depth == 0 => {
                parts.push(text[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts
}

/// The members of a tuple item, with `Optional[X]`, `Union[A, B]` and a quoted annotation
/// spelled out: `Optional[str]` and `"str | None"` are `["str", "None"]`.
fn union_members(item: &str) -> Vec<&str> {
    let parts = split_top(item, '|');
    if parts.len() > 1 {
        return parts.into_iter().flat_map(union_members).collect();
    }
    let item = item.trim();
    let quoted = ['"', '\''].iter().find_map(|&quote| {
        item.strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
    });
    if let Some(inner) = quoted {
        return union_members(inner);
    }
    let bare = item.strip_prefix("typing.").unwrap_or(item);
    if let Some(inner) = bare
        .strip_prefix("Optional[")
        .and_then(|rest| rest.strip_suffix(']'))
    {
        let mut members = union_members(inner);
        members.push("None");
        return members;
    }
    if let Some(inner) = bare
        .strip_prefix("Union[")
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return split_top(inner, ',')
            .into_iter()
            .flat_map(union_members)
            .collect();
    }
    vec![item]
}

/// `annotated` with each `Optional[X]`, `Union[A, B]` or quoted item spelled `A | B | None`,
/// as sqlty writes it.
fn spell_unions(annotated: &str) -> String {
    let Some(items) = tuple_items(annotated) else {
        return annotated.to_string();
    };
    let items: Vec<String> = items
        .iter()
        .map(|item| {
            let members = union_members(item);
            let mut spelled: Vec<&str> = members.iter().copied().filter(|m| *m != "None").collect();
            if spelled.len() < members.len() {
                spelled.push("None");
            }
            spelled.join(" | ")
        })
        .collect();
    format!("tuple[{}]", items.join(", "))
}

/// Whether two tuple items are the same union, in any order and spelling.
fn same_union(annotated: &str, inferred: &str) -> bool {
    let (ours, theirs) = (union_members(annotated), union_members(inferred));
    ours.iter().all(|member| theirs.contains(member))
        && theirs.iter().all(|member| ours.contains(member))
}

fn literal_member(text: &str) -> Option<Lit> {
    let Some(quote) = text.chars().next().filter(|c| matches!(c, '\'' | '"')) else {
        return text.parse().ok().map(Lit::Int);
    };
    let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
    let (mut out, mut chars) = (String::new(), inner.chars());
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            other => out.push(other),
        }
    }
    Some(Lit::Str(out))
}

fn collect_literals(
    ty: &str,
    values: &mut Vec<Lit>,
    optional: &mut bool,
    found: &mut bool,
) -> Option<()> {
    for part in split_top(ty, '|') {
        if part == "None" {
            *optional = true;
        } else if let Some(inner) = part
            .strip_prefix("Optional[")
            .and_then(|rest| rest.strip_suffix(']'))
        {
            *optional = true;
            collect_literals(inner, values, optional, found)?;
        } else {
            let inner = part
                .strip_suffix(']')?
                .split_once('[')
                .filter(|(head, _)| head.rsplit('.').next() == Some("Literal"))?
                .1;
            for item in split_top(inner, ',') {
                let item = literal_member(item)?;
                if !values.contains(&item) {
                    values.push(item);
                }
            }
            *found = true;
        }
    }
    Some(())
}

/// The values of a `Literal` annotation or inferred type, and whether it is also `None`:
/// `Literal['a', "b"]`, `typing.Literal[1] | None`, `Optional[Literal['a']]`. Quotes,
/// order, repeats and the module spelling do not matter. `None` for any other type.
fn literal_set(ty: &str) -> Option<(Vec<Lit>, bool)> {
    let (mut values, mut optional, mut found) = (Vec::new(), false, false);
    collect_literals(ty, &mut values, &mut optional, &mut found)?;
    found.then_some((values, optional))
}

/// An annotated item and an inferred item that are both `Literal`s.
struct LiteralPair {
    annotated: Vec<Lit>,
    inferred: Vec<Lit>,
    same_nullability: bool,
}

fn literal_pair(annotated: &str, inferred: &str) -> Option<LiteralPair> {
    let (annotated, a_none) = literal_set(annotated)?;
    let (inferred, i_none) = literal_set(inferred)?;
    Some(LiteralPair {
        annotated,
        inferred,
        same_nullability: a_none == i_none,
    })
}

/// `literal-mismatch` and `redundant-literal` for the `Literal` items of a `tuple[...]`
/// annotation, against the inferred row type. Items whose nullability differs are
/// `stale-type`'s.
fn literal_findings(annotated: &str, inferred: &str) -> Vec<(Rule, String)> {
    let (Some(ours), Some(theirs)) = (tuple_items(annotated), tuple_items(inferred)) else {
        return Vec::new();
    };
    if ours.len() != theirs.len() {
        return Vec::new();
    }
    let show = |values: &[&Lit]| {
        values
            .iter()
            .map(|v| v.show())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut found = Vec::new();
    for (at, (a, i)) in ours.iter().zip(&theirs).enumerate() {
        let Some(pair) = literal_pair(a, i).filter(|pair| pair.same_nullability) else {
            continue;
        };
        let missing: Vec<&Lit> = pair
            .inferred
            .iter()
            .filter(|v| !pair.annotated.contains(v))
            .collect();
        let extra: Vec<&Lit> = pair
            .annotated
            .iter()
            .filter(|v| !pair.inferred.contains(v))
            .collect();
        if !missing.is_empty() {
            found.push((
                Rule::LiteralMismatch,
                format!(
                    "SQL[{annotated}] item {at} is {a} but its query column can be {}",
                    show(&missing)
                ),
            ));
        } else if !extra.is_empty() {
            found.push((
                Rule::RedundantLiteral,
                format!(
                    "SQL[{annotated}] item {at} is {a} but its query column is never {}",
                    show(&extra)
                ),
            ));
        }
    }
    found
}

/// Whether the annotation `a` is the `str` or `int` that an inferred `typing.Literal[...]`
/// item `i` (optionally `| None`) is a subtype of: less precise, but not stale.
fn covers_literal(a: &str, i: &str) -> bool {
    let (core, optional) = match i.strip_suffix(" | None") {
        Some(core) => (core, true),
        None => (i, false),
    };
    let Some(values) = core.strip_prefix("typing.Literal[") else {
        return false;
    };
    let base = if values.starts_with('\'') {
        "str"
    } else {
        "int"
    };
    a == base || (optional && a.strip_suffix(" | None") == Some(base))
}

/// Whether `annotated` is `inferred`, narrows a `typing.Any` item to any type, or
/// parametrises some of its generics (`tuple[int, list[str]]` for `tuple[int, list]`
/// or `tuple[int, list[int]]`), or is the `str` / `int` of an inferred `Literal`, so it is
/// not stale.
///
/// Element types are not checked.
pub(crate) fn refines_tuple(annotated: &str, inferred: &str) -> bool {
    fn balanced(args: &str) -> bool {
        let mut depth = 0i32;
        args.bytes().all(|byte| {
            depth += match byte {
                b'[' => 1,
                b']' => -1,
                _ => 0,
            };
            depth >= 0
        }) && depth == 0
    }
    match (tuple_items(annotated), tuple_items(inferred)) {
        (Some(ours), Some(theirs)) if ours.len() == theirs.len() => {
            ours.iter().zip(&theirs).all(|(a, i)| {
                let base = i.split('[').next().unwrap_or(i);
                a == i
                    || same_union(a, i)
                    || covers_literal(a, i)
                    || literal_pair(a, i).is_some_and(|pair| pair.same_nullability)
                    || *i == "typing.Any"
                    || (["list", "dict", "set", "frozenset", "tuple"].contains(&base)
                        && a.strip_prefix(base)
                            .and_then(|rest| rest.strip_prefix('['))
                            .and_then(|rest| rest.strip_suffix(']'))
                            .is_some_and(balanced))
            })
        }
        _ => false,
    }
}

/// Whether every row of the inferred `tuple[...]` is a row of the annotated one: `str | None`
/// admits `str`, `str` admits `Literal['a']`, and `object` or `typing.Any` admit anything.
fn admits_tuple(annotated: &str, inferred: &str) -> bool {
    fn literal_class(member: &str) -> Option<&'static str> {
        let values = member
            .strip_prefix("typing.")
            .unwrap_or(member)
            .strip_prefix("Literal[")?
            .strip_suffix(']')?;
        let values = split_top(values, ',');
        if values.iter().all(|v| v.starts_with(['\'', '"'])) {
            Some("str")
        } else if values.iter().all(|v| matches!(*v, "True" | "False")) {
            Some("bool")
        } else if values.iter().all(|v| v.parse::<i64>().is_ok()) {
            Some("int")
        } else {
            None
        }
    }
    fn admits(annotated: &str, inferred: &str) -> bool {
        let members = union_members(annotated);
        members
            .iter()
            .any(|m| matches!(*m, "typing.Any" | "Any" | "object"))
            || split_top(inferred, '|').iter().all(|member| {
                members.contains(member)
                    || literal_class(member).is_some_and(|class| members.contains(&class))
            })
    }
    match (tuple_items(annotated), tuple_items(inferred)) {
        (Some(ours), Some(theirs)) => match ours.as_slice() {
            [each, "..."] => theirs.iter().all(|i| admits(each, i)),
            _ => ours.len() == theirs.len() && ours.iter().zip(&theirs).all(|(a, i)| admits(a, i)),
        },
        _ => false,
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use crate::analyses::ANALYZED;
    use sqlty_sql::analyzer::SchemaData;
    use std::collections::HashMap;

    fn check_source(
        source: &str,
        dialect: &str,
        schema: Option<&SchemaData>,
        rules: &RuleConfig,
        style: Option<&str>,
        untyped: bool,
        any_calls: &[usize],
    ) -> Vec<Diagnostic> {
        let options = Options {
            dialect: dialect.parse().unwrap(),
            schema,
            style: ImportStyle::or_default(style),
            untyped,
        };
        super::check_source(source, &options, rules, any_calls)
    }

    fn override_rule(rule: &str, severity: &str) -> RuleConfig {
        let overrides = HashMap::from([(rule.to_string(), severity.to_string())]);
        RuleConfig::from_overrides(Some(overrides)).unwrap()
    }

    #[test]
    fn test_each_query_is_analyzed_once() {
        let (schema, _) = sqlty_sql::analyzer::load_schema_with_skipped(
            "CREATE TABLE users (id INTEGER NOT NULL, name TEXT);",
            "postgres",
        );
        let source = concat!(
            "from sqlty import SQL\n",
            "a = \"--sql\\nSELECT id, nope FROM users\"\n",
            "b = SQL[tuple[str]](\"--sql\\nSELECT * FROM users\")\n",
            "c = SQL[tuple[str]](\"--sql\\nSELECT * FROM users\")\n",
            "d = SQL[tuple[int]](\"--sql\\nSELEC 1\")\n",
            "e = \"--sql\\nSELECT id, nope FROM users\"\n",
        );
        ANALYZED.with(|count| count.set(0));
        let diags = check_source(
            source,
            "postgres",
            Some(&schema),
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        let rules: Vec<Rule> = diags.iter().map(|d| d.rule).collect();
        assert!(rules.contains(&Rule::UnknownColumn), "{rules:?}");
        assert!(rules.contains(&Rule::SelectStar), "{rules:?}");
        assert!(rules.contains(&Rule::NarrowType), "{rules:?}");
        assert!(rules.contains(&Rule::UnparsedQuery), "{rules:?}");
        assert_eq!(ANALYZED.with(std::cell::Cell::get), 3);
    }

    #[test]
    fn test_detects_stale_rewrite() {
        let source = r#"q = "--sql\nSELECT 1::INTEGER""#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule, Rule::StaleRewrite);
    }

    #[test]
    fn test_stale_rewrite_fix_imports_the_wrapper() {
        let options = Options {
            dialect: "postgres".parse().unwrap(),
            schema: None,
            style: ImportStyle::or_default(None),
            untyped: false,
        };
        let diags = check_source_with_imports(
            r#"q = "--sql\nSELECT 1::INTEGER""#,
            &options,
            &RuleConfig::default(),
            &[],
        );
        let [diag] = diags.as_slice() else {
            panic!("{diags:?}")
        };
        assert_eq!(diag.rule, Rule::StaleRewrite);
        assert!(
            diag.fix
                .iter()
                .any(|edit| edit.replacement.contains("from sqlty import SQL")),
            "{:?}",
            diag.fix
        );
    }

    #[test]
    fn test_stale_rewrite_agrees_with_rewrite() {
        for (source, line) in [
            ("q = \"\"\"\n--sql\nSELECT 1::INTEGER AS n\"\"\"", 1),
            (
                "x = 1\nq = SQL[tuple[int]](\"--sql\\nSELECT 1\"), \"--sql\\nSELECT 2\"",
                2,
            ),
            ("q = '  --sql\\nSELECT 1'", 1),
        ] {
            let diags = check_source(
                source,
                "postgres",
                None,
                &RuleConfig::default(),
                None,
                false,
                &[],
            );
            let lines: Vec<usize> = diags
                .iter()
                .filter(|d| d.rule == Rule::StaleRewrite)
                .map(|d| d.line)
                .collect();
            assert_eq!(lines, vec![line], "{source}");
        }
    }

    #[test]
    fn test_unwrappable_string_is_not_stale() {
        for source in [
            r#"q = "--sql SELECT 1::INTEGER""#,
            r#"q = "--sql\nDROP TABLE t""#,
        ] {
            let diags = check_source(
                source,
                "postgres",
                None,
                &RuleConfig::default(),
                None,
                false,
                &[],
            );
            assert!(
                diags.iter().all(|d| d.rule != Rule::StaleRewrite),
                "{source}"
            );
        }
    }

    #[test]
    fn test_untyped_rows_are_stale_with_sentinel() {
        let source = r#"q = "--sql\nSELECT x, y FROM pairs""#;
        assert!(check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[]
        )
        .is_empty());
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            true,
            &[],
        );
        assert_eq!(diags[0].rule, Rule::StaleRewrite);
    }

    #[test]
    fn test_clean_no_stale() {
        let source = r#"q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")"#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        let stale_rewrites: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == Rule::StaleRewrite)
            .collect();
        assert!(stale_rewrites.is_empty());
    }

    #[test]
    fn test_detects_stale_type() {
        let source = r#"q = SQL[tuple[str]]("--sql\nSELECT id::INTEGER FROM t")"#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        let narrow: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == Rule::NarrowType)
            .collect();
        assert_eq!(narrow.len(), 1);
        assert!(narrow[0].message.contains("tuple[int]"));
    }

    #[test]
    fn test_wider_annotation_is_stale_not_narrow() {
        for (annotated, inferred, admitted) in [
            ("tuple[str | None]", "tuple[str]", true),
            ("tuple[object, typing.Any]", "tuple[int | None, str]", true),
            (
                "tuple[str, int, bool]",
                "tuple[Literal['a', \"b\"], typing.Literal[-1, 2], Literal[True]]",
                true,
            ),
            ("tuple[str]", "tuple[str | None]", false),
            ("tuple[int]", "tuple[int, str]", false),
            ("tuple[int]", "tuple[Literal['a']]", false),
            ("tuple[int]", "dict[str, int]", false),
        ] {
            assert_eq!(
                admits_tuple(annotated, inferred),
                admitted,
                "{annotated} {inferred}"
            );
        }
    }

    #[test]
    fn test_qualify_leaves_quoted_text_alone() {
        let imported = [("Decimal".to_string(), "decimal.Decimal".to_string())];
        assert_eq!(
            qualify(
                "tuple[Decimal, Literal['Decimal', \"a\\\"Decimal\"], Decimals]",
                &imported
            ),
            "tuple[decimal.Decimal, Literal['Decimal', \"a\\\"Decimal\"], Decimals]"
        );
    }

    #[test]
    fn test_parametrised_tuple_item_is_not_stale() {
        let source =
            r#"q = SQL[tuple[int, list[str]]]("--sql\nSELECT 1::INTEGER, t::TEXT[] FROM t")"#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        assert!(diags.iter().all(|d| d.rule != Rule::StaleType));
        assert!(refines_tuple("tuple[int, list[str]]", "tuple[int, list]"));
        assert!(!refines_tuple("tuple[str, list[str]]", "tuple[int, list]"));
        assert!(!refines_tuple("tuple[int, list[str]]", "tuple[int, li]"));
        assert!(!refines_tuple("tuple[int[str]]", "tuple[int]"));
        assert!(!refines_tuple("tuple[[int]]", "tuple[]"));
        assert!(!refines_tuple(
            "tuple[int, list[str] | str]",
            "tuple[int, list]"
        ));
        assert!(!refines_tuple(
            "tuple[list[str] | list[int]]",
            "tuple[list]"
        ));
        assert!(!refines_tuple(
            "tuple[int, list[str] | None]",
            "tuple[int, list]"
        ));
        assert!(!refines_tuple("tuple[int, list[str]]", "tuple[int]"));
        assert!(!refines_tuple("list[str]", "list"));
        assert!(refines_tuple(
            "tuple[dict[str, list[int]], int]",
            "tuple[dict, int]"
        ));
        assert!(refines_tuple("tuple[list[list[int]]]", "tuple[list]"));
        assert!(refines_tuple("tuple[list[str]]", "tuple[list[int]]"));
        assert!(!refines_tuple("tuple[set[str]]", "tuple[list[int]]"));
        assert!(refines_tuple(
            "tuple[list[str], dict]",
            "tuple[typing.Any, dict]"
        ));
        assert!(!refines_tuple("tuple[int]", "tuple[typing.Any, dict]"));
    }

    #[test]
    fn test_rule_override_ignore() {
        let source = r#"q = "--sql SELECT 1::INTEGER""#;
        let rules = override_rule("stale-rewrite", "ignore");
        let diags = check_source(source, "postgres", None, &rules, None, false, &[]);
        let stale_rewrites: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == Rule::StaleRewrite)
            .collect();
        assert!(stale_rewrites.is_empty());
    }

    #[test]
    fn test_detects_inline_sql_comment_unwrapped() {
        let source = r#"q = "--sql SELECT 1::INTEGER""#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        let inline: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == Rule::InlineSqlComment)
            .collect();
        assert_eq!(inline.len(), 1);
        assert!(inline[0].message.contains("SQL comment"));
    }

    #[test]
    fn test_no_inline_sql_comment_with_newline() {
        let source = r#"q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")"#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        let inline: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == Rule::InlineSqlComment)
            .collect();
        assert!(inline.is_empty());
    }

    #[test]
    fn test_detects_inline_sql_comment_wrapped() {
        let source = r#"q = SQL[tuple[int]]("--sql SELECT 1::INTEGER")"#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        let inline: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == Rule::InlineSqlComment)
            .collect();
        assert_eq!(inline.len(), 1);
    }

    #[test]
    fn test_inline_sql_comment_ignored_when_disabled() {
        let source = r#"q = "--sql SELECT 1::INTEGER""#;
        let rules = override_rule("inline-sql-comment", "ignore");
        let diags = check_source(source, "postgres", None, &rules, None, false, &[]);
        let inline: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == Rule::InlineSqlComment)
            .collect();
        assert!(inline.is_empty());
    }

    #[test]
    fn test_check_with_alias_import_style() {
        let source = r#"q = Q[tuple[int]]("--sql\nSELECT 1::INTEGER")"#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            Some("from sqlty import SQL as Q"),
            false,
            &[],
        );
        let stale_rewrites: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == Rule::StaleRewrite)
            .collect();
        assert!(stale_rewrites.is_empty());
    }

    #[test]
    fn test_check_with_module_import_style() {
        let source = r#"q = sqlty.SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")"#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            Some("import sqlty"),
            false,
            &[],
        );
        let stale_rewrites: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == Rule::StaleRewrite)
            .collect();
        assert!(stale_rewrites.is_empty());
    }

    #[test]
    fn test_name_rules_are_on_by_default() {
        let schema = Some(sqlty_sql::analyzer::load_schema_with_skipped(
            "CREATE TABLE users (id INT)",
            "postgres",
        ));
        let schema = schema.map(|(schema, _)| schema);
        let source = r#"q = SQL[tuple[int]]("--sql\nSELECT nope FROM users")"#;
        assert!(!check_source(
            source,
            "postgres",
            schema.as_deref(),
            &RuleConfig::default(),
            None,
            false,
            &[]
        )
        .is_empty());
        let rules = override_rule("unknown-column", "error");
        let diags = check_source(
            source,
            "postgres",
            schema.as_deref(),
            &rules,
            None,
            false,
            &[],
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule, Rule::UnknownColumn);
        assert_eq!(diags[0].severity, Severity::Error);
    }

    #[test]
    fn test_untyped_query() {
        let source = r#"q = SQL[UNTYPED]("--sql\nSELECT x, y FROM pairs")"#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule, Rule::UntypedQuery);
        assert!(diags[0].message.contains("add casts"));
    }

    #[test]
    fn test_untyped_query_now_inferable() {
        let source = r#"q = sqlty.SQL[sqlty.UNTYPED]("--sql\nSELECT 1::INTEGER")"#;
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            Some("import sqlty"),
            false,
            &[],
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].message,
            "sqlty.SQL[sqlty.UNTYPED] can now be sqlty.SQL[tuple[int]]; run sqlty check --fix"
        );
    }

    #[test]
    fn test_any_calls_skip_unchecked_query() {
        let source = "a = SQL[A](\"--sql\\nSELECT 1\" + x)\nb = SQL[A](r\"--sql\\nSELECT 1\")\nc = SQL[A](\"--sql\\nSELECT 1\" + x)\n";
        let any: Vec<usize> = source
            .match_indices("SQL")
            .map(|(i, _)| i)
            .take(2)
            .collect();
        let lines = |diags: Vec<Diagnostic>| diags.into_iter().map(|d| d.line).collect::<Vec<_>>();
        assert_eq!(
            lines(check_source(
                source,
                "postgres",
                None,
                &RuleConfig::default(),
                None,
                false,
                &any
            )),
            [3]
        );
        assert_eq!(
            lines(check_source(
                source,
                "postgres",
                None,
                &RuleConfig::default(),
                None,
                false,
                &[]
            )),
            [1, 2, 3]
        );
        let sites = query_sites(source, &ImportStyle::default(), &any);
        assert_eq!(sites.iter().map(|s| s.0).collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn test_skipped_and_unchecked_queries() {
        let source = "a = (\"--sql\\nSELECT 1 \"\n     f\"AS n{x}\")\nb = SQL[T](\"--sql\\nSELECT 1\" + x)\nc = r\"--sql\\nSELECT 1\"\n";
        let diags: Vec<(Rule, usize)> = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        )
        .into_iter()
        .map(|d| (d.rule, d.line))
        .collect();
        assert_eq!(
            diags,
            vec![
                (Rule::FstringSkipped, 1),
                (Rule::UncheckedQuery, 3),
                (Rule::UncheckedQuery, 4),
            ]
        );
    }

    #[test]
    fn test_every_wrapper_on_a_line() {
        let source = "a, b = SQL[tuple[int]](\"--sql\\nSELECT 1\"), SQL[tuple[int]](\"--sql\\nSELECT 'x'::TEXT\")";
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].message,
            "SQL[tuple[int]] should be SQL[tuple[str]]"
        );
    }

    #[test]
    fn test_wrapper_calls_span_lines() {
        let source = r#"q = SQL[tuple[str]]("""--sql
SELECT 1""")
r = SQL[T](
    "-- sql\nSELECT 2",
)
s = SQL[T]("plain")
"#;
        let queries: Vec<(usize, Option<String>)> =
            wrapped_queries(&Scan::new(source, &ImportStyle::default().wrapper_name))
                .into_iter()
                .map(|(line, _, query, _)| (line, query))
                .collect();
        assert_eq!(
            queries,
            vec![
                (1, Some("--sql\nSELECT 1".to_string())),
                (3, Some("--sql\nSELECT 2".to_string())),
                (6, None),
            ]
        );
    }

    #[test]
    fn helpers_read_quoted_optional_and_escaped_annotations() {
        assert_eq!(union_members("\"str | None\""), ["str", "None"]);
        assert_eq!(spell_unions("int"), "int");
        assert_eq!(
            literal_member(r"'\n\r\t\''"),
            Some(Lit::Str("\n\r\t'".to_string()))
        );
        assert_eq!(literal_member(r"'\"), None);
        assert_eq!(
            literal_set("Optional[Literal['a']]"),
            Some((vec![Lit::Str("a".to_string())], true))
        );
        assert!(literal_findings("int", "tuple[int]").is_empty());
        assert_eq!(
            literal_findings("tuple[Literal[1]]", "tuple[Literal[1, 2]]"),
            [(
                Rule::LiteralMismatch,
                "SQL[tuple[Literal[1]]] item 0 is Literal[1] but its query column can be 2"
                    .to_string()
            )]
        );
        assert!(!admits_tuple("tuple[int]", "tuple[Literal[1.5]]"));
        assert!(skipped_message(Rule::TstringSkipped).starts_with("t-string"));
        assert_eq!(
            select_star_finding("SELECT * FROMM t", "postgres", true).map(|f| f.0),
            Some(Rule::SelectStar)
        );
    }

    #[test]
    fn rarer_untyped_causes_unwrapped_calls_and_unexpanded_stars() {
        let (schema, _) = sqlty_sql::analyzer::load_schema_with_skipped(
            r#"CREATE TABLE t ("Id" INT, a INT);"#,
            "postgres",
        );
        let check = |source: &str| {
            check_source(
                source,
                "postgres",
                Some(&schema),
                &RuleConfig::default(),
                None,
                false,
                &[],
            )
        };
        let found: Vec<String> = check(concat!(
            "q = SQL[UNTYPED](\"--sql\\nSELECT 1::nope\")\n",
            "r = SQL[UNTYPED](\"--sql\\nSELECT nope FROM t\")\n",
        ))
        .into_iter()
        .filter(|d| d.rule == Rule::UntypedQuery)
        .map(|d| d.message)
        .collect();
        assert!(
            found[0].ends_with("; declare the type in the schema"),
            "{found:?}"
        );
        assert!(!found[1].ends_with("in the schema"), "{found:?}");
        assert!(check("from sqlty import SQL\nq = SQL(\"SELEC 1\")\n").is_empty());
        let star = check("q = SQL[tuple[int, int]](\"--sql\\nSELECT * FROM t\")\n");
        assert_eq!(star[0].rule, Rule::SelectStar);
        assert!(star[0].fix.is_empty());
    }
}
