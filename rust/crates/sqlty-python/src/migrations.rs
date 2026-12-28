//! The migration checks of `sqlty breaking` and the schema checks of `sqlty check`, with the
//! user's severities and suppressions.

use crate::checker::{query_sites, SiteKind};
use crate::diagnostic::Diagnostic;
use crate::edit::Edit;
use crate::lines::Lines;
use crate::options::ImportStyle;
use crate::queries::{split, Format};
use crate::rules::{Rule, RuleConfig};
use crate::suppress::{apply_sql, sql_ignores};
use sqlty_sql::migrations::{Migration, MigrationTool};
use std::collections::HashSet;

/// The diagnostics of each of `files`, PostgreSQL migrations in the order they run, for the
/// statements `baseline` does not have. `-- sqlty: ignore[rule]` on a statement's first line,
/// or alone on its line above the statement, drops its diagnostic.
pub fn check_migrations(
    baseline: &str,
    files: &[&str],
    rules: &RuleConfig,
) -> Vec<Vec<Diagnostic>> {
    let files: Vec<(&str, &RuleConfig)> = files.iter().map(|sql| (*sql, rules)).collect();
    check_migrations_with(baseline, &files, &[], None)
}

/// [`check_migrations`] with the rules of each file: `[(sql, rules)]`, the severities of
/// the overrides its path matches; and the queries of the code deployed with them,
/// `[(label, sql)]` as [`queries_of`] gives them. `tool` runs the files that carry no goose
/// or dbmate marker.
pub fn check_migrations_with(
    baseline: &str,
    files: &[(&str, &RuleConfig)],
    writers: &[(String, String)],
    tool: Option<MigrationTool>,
) -> Vec<Vec<Diagnostic>> {
    let sources: Vec<Migration> = files
        .iter()
        .map(|(sql, rules)| Migration {
            sql,
            lock_timeout_max: rules.lock_timeout_max.as_deref(),
            tool,
        })
        .collect();
    sqlty_sql::migrations::check_with(baseline, &sources, writers)
        .into_iter()
        .zip(files)
        .map(|(found, (sql, rules))| diagnosed(sql, found, rules))
        .collect()
}

/// The schema checks of `sqlty check` (`tenant-policy` and the row-level security rules)
/// of each of `files`, whose texts joined with `\n` are the SQL `schema` was loaded from,
/// each with its rules.
/// `-- sqlty: ignore[rule]` drops a diagnostic as in [`check_migrations`].
///
/// Example:
///
/// ```
/// use sqlty_python::migrations::check_schema;
/// use sqlty_python::rules::RuleConfig;
/// use sqlty_sql::analyzer::load_schema_with_skipped;
///
/// let sql = "CREATE TABLE notes (org_id INT);\nALTER TABLE notes ENABLE ROW LEVEL SECURITY;\n\
///            CREATE POLICY t ON notes USING (org_id = current_setting('app.org')::int);";
/// let (schema, _) = load_schema_with_skipped(sql, "postgres");
/// let rules = RuleConfig::default();
/// let found = check_schema(&schema, &[(sql, &rules)]);
/// assert_eq!(found[0][0].line, 2);
/// ```
pub fn check_schema(
    schema: &sqlty_sql::analyzer::SchemaData,
    files: &[(&str, &RuleConfig)],
) -> Vec<Vec<Diagnostic>> {
    let mut findings = schema.tenant_policies();
    findings.extend(schema.policy_risks());
    findings.sort_by_key(|finding| finding.span.start);
    let mut findings = findings.into_iter().peekable();
    let mut start = 0;
    files
        .iter()
        .map(|(sql, rules)| {
            let end = start + sql.len();
            let mut own = Vec::new();
            while let Some(found) = findings.next_if(|found| found.span.start <= end) {
                if found.span.start >= start && found.span.end <= end {
                    let span = found.span.start - start..found.span.end - start;
                    own.push(sqlty_sql::migrations::Finding { span, ..found });
                }
            }
            start = end + 1;
            diagnosed(sql, own, rules)
        })
        .collect()
}

fn diagnosed(
    sql: &str,
    found: Vec<sqlty_sql::migrations::Finding>,
    rules: &RuleConfig,
) -> Vec<Diagnostic> {
    let lines = Lines::new(sql);
    let found: Vec<Diagnostic> = found
        .into_iter()
        .filter(|finding| rules.is_enabled(finding.rule))
        .map(|finding| Diagnostic {
            rule: finding.rule,
            message: finding.message,
            severity: rules.severity(finding.rule),
            line: lines.line(finding.span.start),
            span: finding.span,
            fix: (finding.fix.into_iter())
                .map(|(range, replacement)| Edit::new(range, replacement))
                .collect(),
            related: Vec::new(),
        })
        .collect();
    let statements: Vec<_> = found.iter().map(|found| found.span.clone()).collect();
    let mut found: Vec<Diagnostic> = apply_sql(&sql_ignores(sql, &statements), found, rules)
        .into_iter()
        .filter(|diagnostic| diagnostic.rule != Rule::UnusedIgnore)
        .collect();
    let concurrent = found.iter().filter(|diagnostic| {
        diagnostic.rule == Rule::MissingConcurrently && !diagnostic.fix.is_empty()
    });
    let concurrent: HashSet<usize> = concurrent.map(|found| found.span.start).collect();
    for diagnostic in &mut found {
        if diagnostic.rule == Rule::MissingLockTimeout
            && concurrent.contains(&diagnostic.span.start)
        {
            diagnostic.fix.clear();
        }
    }
    found
}

/// The queries of a Python module (`format` `None`) or a `.sql` query file in `format`,
/// each as `(path:line, sql)`: the deployed writers [`check_migrations_with`] checks a
/// backfill against.
pub fn queries_of(
    path: &str,
    text: &str,
    style: &ImportStyle,
    format: Option<Format>,
) -> Vec<(String, String)> {
    let Some(format) = format else {
        let sites = query_sites(text, style, &[]);
        let queries = sites
            .into_iter()
            .filter(|(.., kind, _)| *kind == SiteKind::Query);
        return queries
            .map(|(line, _, sql)| (format!("{path}:{line}"), sql))
            .collect();
    };
    let lines = Lines::new(text);
    let stem = path.rsplit('/').next().unwrap_or(path);
    split(text, format, stem.strip_suffix(".sql").unwrap_or(stem))
        .into_iter()
        .map(|query| {
            (
                format!("{path}:{}", lines.line(query.body.start)),
                query.sql,
            )
        })
        .collect()
}
