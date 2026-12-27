//! The lexing pass: what a module's strings and `SQL[T](...)` calls tell without its syntax
//! tree, so it runs on a module that does not parse too.
//!
//! It reports `--sql` strings left unwrapped (`stale-rewrite`) or whose marker the database
//! misreads (`inline-sql-comment`, `mysql-sql-marker`), `SQL[T]` annotations the inferred row
//! type does not match (`stale-type`, `narrow-type`, `untyped-query`, ...), `SELECT *`, strings it
//! cannot read (`fstring-skipped`, `tstring-skipped`, `unchecked-query`, unless the call is
//! one of `any_calls`), and what the analyzer finds in each query.

use regex::Regex;
use std::cell::{Cell, LazyCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use crate::analyses::{Analyses, Analysis};
pub use crate::diagnostic::{Diagnostic, Related};
use crate::edit::Edit;
use crate::header::import_edit;
use crate::import_lines::{imported_names, Spelling};
use crate::options::{Dialect, Options};
use crate::rewriter::{type_modules, wraps, ImportStyle, WrapperImports};
use crate::rules::{Group, Rule, RuleConfig, SQL_RULES};
use crate::scan::Scan;
use crate::sql_marker::{
    after_marker, decode_escapes, ends_marker_line, extract_string_content, marked_query,
    strip_line_break,
};
use crate::wrappers::{content, query_offset, Call};
use sqlty_sql::analyzer::{expand_star, parse, route, unknown_database, SchemaData};
use std::ops::Range;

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

pub(crate) static INLINE_SQL_COMMENT_CONTENT: LazyLock<Regex> =
    LazyLock::new(|| sqlty_sql::regex(&format!("^{INLINE_SQL_COMMENT}")));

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

/// The lexing-pass diagnostics of `source`, without the imports their fixes need; the
/// `SQL[typing.Any](...)` calls at `any_calls` are not `unchecked-query`.
pub fn check_source(
    source: &str,
    options: &Options,
    rules: &RuleConfig,
    any_calls: &[usize],
) -> Vec<Diagnostic> {
    let scan = Scan::new(source, &options.style.wrapper_name);
    check_source_with(&scan, options, rules, any_calls, &Analyses::new(options))
}

/// [`check_source`] with the imports its fixes need added to them, scanning `source` once.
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
        spelling: Spelling::of(scan.source(), scan.imports()),
        imported: imported_names(scan.imports()),
        analyses,
    };
    if matches!(options.dialect, Dialect::MySql(_)) {
        checker.mysql_markers();
    }
    if rules.is_enabled(Rule::StaleRewrite) {
        checker.stale_rewrites();
    }
    checker.unwrapped_strings();
    checker.wrapped_calls();
    checker.finish()
}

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
    let missing = LazyCell::new(|| WrapperImports::missing_in(scan, &options.style, &modules));
    let mut by_lines: HashMap<Vec<String>, Edit> = HashMap::new();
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
            let lines = missing.needed_by(&[&head]);
            if lines.is_empty() {
                continue;
            }
            let edit = by_lines
                .entry(lines)
                .or_insert_with_key(|lines| import_edit(source, lines));
            if !imports.contains(edit) {
                imports.push(edit.clone());
            }
        }
        diag.fix.splice(0..0, imports);
    }
}

struct At {
    line: usize,
    span: Range<usize>,
}

impl At {
    fn new(scan: &Scan, span: Range<usize>) -> Self {
        Self::at_line(scan.lines.line(span.start), span)
    }

    fn at_line(line: usize, span: Range<usize>) -> Self {
        Self { line, span }
    }
}

struct Checker<'a> {
    scan: &'a Scan<'a>,
    options: &'a Options<'a>,
    rules: &'a RuleConfig,
    any_calls: Vec<usize>,
    diagnostics: Vec<Diagnostic>,
    spelling: Spelling,
    imported: Vec<(String, String)>,
    analyses: &'a Analyses<'a>,
}

impl Checker<'_> {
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

    fn stale_rewrites(&mut self) {
        let scan = self.scan;
        let edits = wraps(scan, self.options, &|content, start| {
            self.infer(&self.analyses.sent(&marked_query(content)?, start))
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
        let marker = if matches!(self.options.dialect, Dialect::MySql(_)) {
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
        let line = scan.lines.line(call.span.start);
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
        self.annotation(call, &query, &At::at_line(line, start..end));
    }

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
                        line: self.scan.lines.line(span.start),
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
    }

    fn select_star(&mut self, call: &Call, sql_content: &str, query: &str, at: &At) {
        let stars = self.analysis(query).parsed.result_stars();
        let (dialect, schema) = route(query, self.options.dialect.name(), self.options.schema);
        let Some((rule, message)) = star_finding(stars, query, schema.is_some_and(|s| !s.absent()))
        else {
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

    fn infer(&self, query: &str) -> Option<String> {
        let row_type = self.analyses.of_bound(query).row_type.clone()?;
        Some(self.options.local(row_type))
    }

    fn untyped_cause(&self, query: &str) -> String {
        let (_, schema) = route(query, self.options.dialect.name(), self.options.schema);
        let has_schema = schema.is_some_and(|schema| !schema.is_empty());
        let analysis = self.analysis(query);
        let cause = analysis
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.rule.group() != Group::Query);
        if let Some(diagnostic) = cause {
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

    fn spell(&self, row_type: String) -> String {
        unqualify(&self.spelling.respell(row_type), &self.imported)
    }

    fn union_of_arms(
        &mut self,
        annotated: &str,
        query: &str,
        annotation: Range<usize>,
        at: &At,
    ) -> bool {
        let members = split_top(annotated, '|');
        if members.len() < 2 || !members.iter().all(|member| member.starts_with("tuple[")) {
            return false;
        }
        let Some(arms) = self.analyses.arms(query) else {
            return false;
        };
        let Some(arms) = arms
            .iter()
            .map(|columns| Some(self.options.local(sqlty_sql::analyzer::row_type(columns)?)))
            .collect::<Option<Vec<String>>>()
        else {
            return false;
        };
        let qualified: Vec<String> = members
            .iter()
            .map(|member| spell_unions(&qualify(member, &self.imported)))
            .collect();
        let spelled: Vec<String> = members.iter().map(|member| spell_unions(member)).collect();
        let accepts = |member: &str, arm: &str| {
            let fits = match (tuple_items(member), tuple_items(arm)) {
                (Some(ours), Some(theirs)) if ours.len() == theirs.len() => {
                    ours.iter().zip(&theirs).all(|(a, i)| {
                        let (a, i) = (format!("tuple[{a}]"), format!("tuple[{i}]"));
                        refines_tuple(&a, &i) || admits_tuple(&a, &i)
                    })
                }
                _ => false,
            };
            fits && literal_findings(member, arm)
                .iter()
                .all(|(rule, _)| *rule != Rule::LiteralMismatch)
        };
        let mut seen: Vec<String> = Vec::with_capacity(arms.len());
        let mut uncovered = Vec::new();
        for arm in arms {
            if seen.contains(&arm) {
                continue;
            }
            seen.push(arm.clone());
            let current = self.spell(arm.clone());
            let covered = spelled.iter().any(|member| accepts(member, &current))
                || qualified.iter().any(|member| accepts(member, &arm))
                || members.iter().any(|member| {
                    (self.canonical(member, &arm))
                        .is_some_and(|(member, arm)| accepts(&member, &arm))
                });
            if !covered {
                uncovered.push(current);
            }
        }
        let spelled_arms: Vec<String> = seen.into_iter().map(|arm| self.spell(arm)).collect();
        let union = merged_arms(&spelled_arms).join(" | ");
        let mut fix = vec![Edit::new(annotation, union)];
        for current in uncovered {
            self.report_fix(
                Rule::NarrowType,
                format!("SQL[{annotated}] has no member for the row type {current}"),
                at,
                std::mem::take(&mut fix),
            );
        }
        true
    }

    fn annotation(&mut self, call: &Call, query: &str, at: &At) {
        let sent = call.sent(query, self.analyses);
        let written = call.row_type(self.scan.source());
        let annotated = without_none(written).unwrap_or(written);
        let no_rows = self.rules.is_enabled(Rule::RowTypeWithoutRows)
            && !matches!(annotated, "None" | "tuple[()]")
            && self.analysis(query).parsed.returns_no_rows();
        if annotated != written && !no_rows {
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
        if no_rows {
            let source = self.scan.source();
            let (fix, edit) = match source[call.annotation.end..].starts_with(',') {
                true => (
                    format!("{wrapper}[None, ...]"),
                    Edit::new(call.annotation.clone(), "None".to_string()),
                ),
                false => (
                    wrapper.clone(),
                    Edit::new(call.annotation.start - 1..call.open, String::new()),
                ),
            };
            self.report_fix(
                Rule::RowTypeWithoutRows,
                format!("{wrapper}[{written}] should be {fix}: the statement returns no rows"),
                at,
                vec![edit],
            );
            return;
        }
        if annotated == untyped_name {
            let untyped = format!("{wrapper}[{untyped_name}]");
            let current = self.infer(&sent).map(|current| self.spell(current));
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

        if self.rules.is_enabled(Rule::NarrowType)
            && (is_scalar(annotated) || is_scalar(&qualify(annotated, &self.imported)))
        {
            if let Some(current) = self
                .infer(&sent)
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
            if class_members(annotated).is_some() {
                return;
            }
            if self.union_of_arms(annotated, &sent, call.annotation.clone(), at) {
                return;
            }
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
        if let Some(inferred) = self.infer(&sent) {
            let current = self.spell(inferred.clone());
            let spelled = spell_unions(annotated);
            let qualified = spell_unions(&qualify(annotated, &self.imported));
            let fits = refines_tuple(&spelled, &current) || refines_tuple(&qualified, &inferred);
            let tied = (!fits)
                .then(|| self.canonical(annotated, &inferred))
                .flatten();
            let tied = |fits: fn(&str, &str) -> bool| {
                (tied.as_ref()).is_some_and(|(annotated, inferred)| fits(annotated, inferred))
            };
            if !fits && !tied(refines_tuple) {
                self.report_fix(
                    if admits_tuple(&spelled, &current)
                        || admits_tuple(&qualified, &inferred)
                        || tied(admits_tuple)
                    {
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

    fn canonical(&self, annotated: &str, inferred: &str) -> Option<(String, String)> {
        let tied = self.analyses.tied();
        let named = Cell::new(false);
        let canonical = |name: &str| {
            let found = tied.canonical(name);
            named.set(named.get() || found.is_some());
            found
        };
        let ours = rename(annotated, |name| {
            canonical(name).or_else(|| qualified(name, &self.imported))
        });
        let theirs = rename(inferred, canonical);
        named.get().then(|| (spell_unions(&ours), theirs))
    }

    fn finish(mut self) -> Vec<Diagnostic> {
        self.diagnostics.sort_by_key(|d| d.line);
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

fn composes(source: &str, at: usize) -> bool {
    source[..at]
        .trim_end()
        .strip_suffix('(')
        .is_some_and(|callee| callee.trim_end().ends_with(".SQL"))
}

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

pub(crate) fn star_finding(
    stars: Option<Vec<String>>,
    query: &str,
    has_schema: bool,
) -> Option<(Rule, String)> {
    let stars = stars.unwrap_or_else(|| {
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
            let line = scan.lines.line(call.span.start);
            sites.push((line, SiteKind::Skipped(Rule::UncheckedQuery), String::new()));
        }
    }
    sites.sort_by_key(|site| site.0);
    sites
}

fn sorted(offsets: &[usize]) -> Vec<usize> {
    let mut offsets = offsets.to_vec();
    offsets.sort_unstable();
    offsets
}

fn holds_start(starts: &[usize], span: &Range<usize>) -> bool {
    let first = starts.partition_point(|&start| start < span.start);
    starts.get(first).is_some_and(|&start| start < span.end)
}

/// `(line, annotation, query, annotation_span)` of a `{wrapper}[T](...)` call: `T` as written
/// without `| None`, the query when its strings are literals, and the byte range of `T`.
pub type WrappedQuery = (usize, String, Option<String>, (usize, usize));

pub(crate) fn wrapped_queries(scan: &Scan<'_>, analyses: &Analyses<'_>) -> Vec<WrappedQuery> {
    let source = scan.source();
    scan.calls
        .iter()
        .map(|call| {
            let query = call.content(source).and_then(|content| {
                let decoded = decode_escapes(&content);
                let rest = after_marker(&decoded)?;
                Some(match strip_line_break(rest) {
                    Some(_) => format!("--sql{rest}"),
                    None => rest.trim().to_string(),
                })
            });
            let query = query.map(|query| call.sent(&query, analyses).into_owned());
            (
                scan.lines.line(call.span.start),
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
            ) || crate::scopes::IMPORTED.contains(&base)
                || base.starts_with("ipaddress.IP")
        })
}

fn merged_arms(arms: &[String]) -> Vec<String> {
    let mut groups: Vec<(Vec<String>, Option<usize>)> = Vec::new();
    for items in arms.iter().filter_map(|arm| tuple_items(arm)) {
        let group = groups.iter_mut().find_map(|(types, varying)| {
            let mut differ = types
                .iter()
                .zip(&items)
                .enumerate()
                .filter(|(_, (ours, theirs))| ours != theirs)
                .map(|(i, _)| i);
            let at = differ.next()?;
            let values = literal_values(items[at])?;
            let fits = differ.next().is_none()
                && varying.is_none_or(|v| v == at)
                && literal_values(&types[at]).is_some();
            fits.then_some((types, varying, at, values))
        });
        match group {
            Some((types, varying, at, values)) => {
                let head = &types[at][..types[at].len() - 1];
                types[at] = format!("{head}, {values}]");
                *varying = Some(at);
            }
            None => groups.push((items.iter().map(|item| (*item).to_string()).collect(), None)),
        }
    }
    groups
        .into_iter()
        .map(|(types, _)| format!("tuple[{}]", types.join(", ")))
        .collect()
}

fn literal_values(item: &str) -> Option<&str> {
    item.find("Literal[")
        .filter(|_| item.ends_with(']'))
        .map(|at| &item[at + "Literal[".len()..item.len() - 1])
}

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

fn qualify(annotation: &str, imported: &[(String, String)]) -> String {
    rename(annotation, |name| qualified(name, imported))
}

fn qualified(name: &str, imported: &[(String, String)]) -> Option<String> {
    let (head, rest) = name.find('.').map_or((name, ""), |dot| name.split_at(dot));
    let (_, qualified) = imported.iter().find(|(binding, _)| binding == head)?;
    Some(format!("{qualified}{rest}"))
}

fn unqualify(row_type: &str, imported: &[(String, String)]) -> String {
    rename(row_type, |name| {
        let (binding, _) = imported.iter().find(|(_, qualified)| {
            qualified == name && qualified.contains('.') && !qualified.starts_with("typing.")
        })?;
        Some(binding.clone())
    })
}

pub(crate) fn rename(text: &str, renamed: impl Fn(&str) -> Option<String>) -> String {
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

pub(crate) fn class_members(row_type: &str) -> Option<Vec<&str>> {
    let members = union_members(row_type);
    let named = |member: &&str| {
        *member != "None"
            && member.split('.').all(|part| {
                part.chars().next().is_some_and(char::is_alphabetic)
                    && part.chars().all(|ch| ch.is_alphanumeric() || ch == '_')
            })
            && member
                .rsplit('.')
                .next()
                .is_some_and(|last| last.starts_with(char::is_uppercase))
    };
    (members.len() > 1 && members.iter().all(named)).then_some(members)
}

pub(crate) fn unchecked_message(written: &str, form: &str) -> String {
    format!("row type {written} is {form}, which sqlty cannot check against the query")
}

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

fn split_top(text: &str, sep: char) -> Vec<&str> {
    let (mut parts, mut depth, mut quote, mut start) = (Vec::new(), 0i32, None, 0);
    let mut escaped = false;
    for (at, ch) in text.char_indices() {
        if let Some(open) = quote {
            match (escaped, ch) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, close) if close == open => quote = None,
                _ => {}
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

fn literal_set(ty: &str) -> Option<(Vec<Lit>, bool)> {
    let (mut values, mut optional, mut found) = (Vec::new(), false, false);
    collect_literals(ty, &mut values, &mut optional, &mut found)?;
    found.then_some((values, optional))
}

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
                    || names_row_class(a, i)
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

fn names_row_class(annotated: &str, inferred: &str) -> bool {
    let class = annotated.strip_suffix(" | None").unwrap_or(annotated);
    let row = inferred.strip_suffix(" | None").unwrap_or(inferred);
    if let (Some(class), Some(row)) = (list_item(class), list_item(row)) {
        return names_row_class(class, row);
    }
    let is_class = class.chars().next().is_some_and(char::is_uppercase)
        && class
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    is_class && row.starts_with("tuple[")
}

fn list_item(text: &str) -> Option<&str> {
    text.strip_prefix("list[")?.strip_suffix(']')
}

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
        } else {
            values
                .iter()
                .all(|v| v.parse::<i64>().is_ok())
                .then_some("int")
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
            style: ImportStyle::parse(style).unwrap_or_default(),
            untyped,
            own: Vec::new(),
        };
        super::check_source(source, &options, rules, any_calls)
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
        assert_eq!(ANALYZED.with(Cell::get), 3);
    }
}
