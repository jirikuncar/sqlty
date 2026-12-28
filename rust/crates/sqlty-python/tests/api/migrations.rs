use crate::common::*;
use sqlty_python::migrations::*;
use sqlty_python::queries::Format;
use sqlty_python::rules::{Rule, RuleConfig, Severity};

const BASELINE: &str = "CREATE TABLE users (id INT, bio TEXT);";

fn rules(overrides: &[(&str, &str)]) -> RuleConfig {
    let overrides: HashMap<String, String> = overrides
        .iter()
        .map(|(rule, severity)| (rule.to_string(), severity.to_string()))
        .collect();
    RuleConfig::from_overrides(Some(overrides)).unwrap()
}

#[test]
fn diagnostics_have_the_configured_severity_and_line() {
    let migration = "SET lock_timeout = '1s';\n\nCREATE INDEX i\n  ON users (bio);";
    let found = check_migrations(
        BASELINE,
        &[migration],
        &rules(&[("missing-concurrently", "warn")]),
    );
    let [diagnostic] = found[0].as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(diagnostic.rule, Rule::MissingConcurrently);
    assert_eq!(diagnostic.severity, Severity::Warn);
    assert_eq!(diagnostic.line, 3);
    assert_eq!(
        &migration[diagnostic.span.clone()],
        "CREATE INDEX i\n  ON users (bio)"
    );
}

#[test]
fn a_backfill_names_a_query_of_a_module_or_a_query_file() {
    let style = ImportStyle::default();
    let module = "from sqlty import SQL\nq = SQL(\"--sql\\nINSERT INTO users (id) VALUES (1)\")\n";
    let file = "-- name: rename!\nUPDATE users SET id = :id;\n";
    let mut writers = queries_of("app/q.py", module, &style, None);
    writers.extend(queries_of(
        "sql/users.sql",
        file,
        &style,
        Some(Format::Auto),
    ));
    let labels: Vec<&str> = writers.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, ["app/q.py:2", "sql/users.sql:2"]);
    let migration = "SET lock_timeout = '1s';\nUPDATE users SET bio = '' WHERE id BETWEEN 1 AND 9;";
    let found = check_migrations_with(BASELINE, &[(migration, &rules(&[]))], &writers, None);
    let [diagnostic] = found[0].as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(diagnostic.rule, Rule::BackfillWithoutWriter);
    assert!(
        diagnostic.message.contains("`app/q.py:2`"),
        "{}",
        diagnostic.message
    );
}

#[test]
fn each_file_has_its_own_severities() {
    let first = "SET lock_timeout = '1s';\nCREATE INDEX a ON users (bio);";
    let second = "SET lock_timeout = '1s';\nCREATE INDEX b ON users (id);";
    let (warn, error) = (
        rules(&[("missing-concurrently", "warn")]),
        rules(&[("missing-concurrently", "error")]),
    );
    let found = check_migrations_with(BASELINE, &[(first, &warn), (second, &error)], &[], None);
    let severities: Vec<Vec<Severity>> = found
        .iter()
        .map(|found| found.iter().map(|d| d.severity).collect())
        .collect();
    assert_eq!(severities, [vec![Severity::Warn], vec![Severity::Error]]);
}

#[test]
fn ignored_rules_and_comments_drop_diagnostics() {
    let migration = "CREATE INDEX i ON users (bio);";
    let off = rules(&[
        ("missing-concurrently", "ignore"),
        ("missing-lock-timeout", "ignore"),
    ]);
    assert!(check_migrations(BASELINE, &[migration], &off)[0].is_empty());
    let commented = "SET lock_timeout = '1s';\nCREATE INDEX i ON users (bio); -- sqlty: ignore[missing-concurrently]\n-- sqlty: ignore[table-rewrite]";
    let found = check_migrations(
        BASELINE,
        &[commented],
        &rules(&[("unused-ignore", "error")]),
    );
    assert!(found.len() == 1 && found[0].is_empty(), "{found:?}");
    let above = "SET lock_timeout = '1s';\n-- sqlty: ignore[missing-concurrently]\nCREATE INDEX i ON users (bio);";
    let found = check_migrations(BASELINE, &[above], &rules(&[]));
    assert!(found[0].is_empty(), "{found:?}");
    let apart = above.replace("]\nCREATE", "]\n\nCREATE");
    let found = check_migrations(BASELINE, &[&apart], &rules(&[]));
    assert_eq!(found[0].len(), 1, "{found:?}");
    let cr = "SET lock_timeout = '1s';\r-- sqlty: ignore[missing-concurrently]\nSELECT 1;\nCREATE INDEX i ON users (bio);";
    let found = check_migrations(BASELINE, &[cr], &rules(&[]));
    assert_eq!(found[0].len(), 1, "{found:?}");
    assert_eq!(found[0][0].line, 4, "{found:?}");
    let block = "SET lock_timeout = '1s';\n-- sqlty: ignore[missing-concurrently]\n/* why */\nCREATE INDEX i\nON users (bio);";
    let found = check_migrations(BASELINE, &[block], &rules(&[("unused-ignore", "error")]));
    assert!(found[0].is_empty(), "{found:?}");
}

#[test]
fn a_bare_carriage_return_ends_a_line() {
    let sql = "SET lock_timeout = '1s';\r\rCREATE INDEX i ON users (bio);\r";
    let found = check_migrations(BASELINE, &[sql], &rules(&[]));
    assert_eq!(found[0].len(), 1, "{found:?}");
    assert_eq!(found[0][0].line, 3, "{found:?}");
}

#[test]
fn a_schema_finding_split_across_files_belongs_to_neither() {
    let (first, second) = (
        "CREATE TABLE notes (org_id INT);\nALTER TABLE notes",
        "ENABLE ROW LEVEL SECURITY;\nCREATE POLICY t ON notes USING (org_id = current_setting('app.org')::int);",
    );
    let (schema, _) =
        sqlty_sql::analyzer::load_schema_with_skipped(&format!("{first}\n{second}"), "postgres");
    let rules = RuleConfig::default();
    let found = check_schema(&schema, &[(first, &rules), (second, &rules)]);
    assert!(found.iter().all(Vec::is_empty), "{found:?}");
    let joined = format!("{first}\n{second}");
    assert_eq!(
        check_schema(&schema, &[(&joined, &rules)])[0][0].span,
        33..76
    );
}

#[test]
fn a_timeout_waits_for_the_index_fix_unless_the_index_stays_as_it_is() {
    let index = "CREATE INDEX i ON users (bio);";
    let ignored = format!("-- sqlty: ignore[missing-concurrently]\n{index}");
    for (migration, severity, edits) in [
        (index, "warn", 0),
        (index, "ignore", 1),
        (ignored.as_str(), "warn", 1),
    ] {
        let mut rules = rules(&[("missing-concurrently", severity)]);
        rules.lock_timeout_max = Some("2s".to_string());
        let found = check_migrations(BASELINE, &[migration], &rules);
        let is_timeout = |found: &&Diagnostic| found.rule == Rule::MissingLockTimeout;
        let timeout = found[0].iter().find(is_timeout).expect("reported");
        assert_eq!(timeout.fix.len(), edits, "{severity}: {migration}");
    }
}
