//! `format_source` and `lint_source`: what the layout and the lint report on query strings.

#![expect(
    clippy::expect_used,
    reason = "a test fails on the first unexpected error"
)]

use std::collections::HashSet;
use std::sync::Arc;

use sqlty_format::pipeline::{check_module, suppressed, Pipeline};
use sqlty_format::{configuration, format_source, lint_source, Configuration};
use sqlty_python::options::Options;
use sqlty_python::rewriter::ImportStyle;
use sqlty_python::rows;
use sqlty_python::rules::RuleConfig;
use sqlty_python::types::symbols::Source;

fn style() -> ImportStyle {
    ImportStyle::parse(None).expect("the default style parses")
}

fn lint(source: &str) -> Vec<(&'static str, &str)> {
    lint_source(source, "postgres", &style(), None)
        .into_iter()
        .map(|found| (found.code, &source[found.span]))
        .collect()
}

fn format(source: &str) -> String {
    format_source(source, "postgres", &style(), None)
}

#[test]
fn a_finding_is_mapped_through_escapes() {
    let source = "q = \"--sql\\n\\tselect 'x\\\\y', distinct(a) from t t1\"\n";
    assert_eq!(
        lint(source),
        [
            ("AL03", "'x\\\\y'"),
            ("AL03", "distinct(a)"),
            ("AL05", "t1")
        ]
    );
}

#[test]
fn a_triple_quoted_query_is_linted() {
    let source = "q = \"\"\"--sql\nselect a from t\ngroup by 1 order by a\"\"\"\n";
    assert_eq!(lint(source), [("AM06", "order by a")]);
}

#[test]
fn placeholders_and_layout_are_not_reported() {
    let source = "q = \"--sql\\nSELECT a FROM t JOIN u ON t.id = u.id WHERE x = %(x)s AND y=?\"\n";
    assert_eq!(lint(source), []);
}

#[test]
fn a_query_in_a_t_string_is_not_linted() {
    assert_eq!(lint("q = t\"--sql\\nselect distinct(a) from {t}\"\n"), []);
}

#[test]
fn every_dialect_is_one_sqruff_knows() {
    let source = "q = \"\"\"--sql\nselect a,b from t\"\"\"\n";
    for dialect in sqlty_sql::Dialect::NAMES {
        let formatted = format_source(source, dialect, &style(), None);
        assert_ne!(formatted, source, "{dialect} is not laid out");
    }
}

#[test]
fn mariadb_and_cockroachdb_are_linted_with_their_own_syntax() {
    let found = |dialect: &str, sql: &str| -> Vec<String> {
        let source = format!("q = \"--sql\\n{sql}\"\n");
        lint_source(&source, dialect, &style(), None)
            .into_iter()
            .map(|found| found.code.to_string())
            .collect()
    };
    for (dialect, sql) in [
        ("mariadb", "INSERT INTO t (a) VALUES (1) RETURNING a"),
        ("cockroachdb", "SELECT a::INT FROM t"),
    ] {
        assert_eq!(found(dialect, sql), Vec::<String>::new(), "{dialect}");
        assert_eq!(
            found(dialect, "SELECT DISTINCT(a) FROM t"),
            ["ST08"],
            "{dialect}"
        );
    }
}

#[test]
fn a_finding_on_a_placeholder_is_not_reported() {
    let source = "q = \"--sql\\nselect distinct(%s), distinct(a) from t\"\n";
    assert_eq!(lint(source), [("AL03", "distinct(a)")]);
}

#[test]
fn blank_lines_stay_blank_and_an_empty_query_stays() {
    assert_eq!(
        format("q = \"\"\"--sql\n  select 1\n\n  from t where b=%s\"\"\"\n"),
        "q = \"\"\"--sql\n  select 1\n\n  from t\n  where b = %s\"\"\"\n"
    );
    let empty = "q = \"\"\"--sql\n   \"\"\"\n";
    assert_eq!(format(empty), empty);
}

#[test]
fn a_long_single_column_query_settles() {
    let once = format(
        "q = \"\"\"--sql\nSELECT 'a fat cat sat on a mat and ate a fat rat'::tsvector @@ \
         'cat & rat'::tsquery\"\"\"\n",
    );
    assert_eq!(format(&once), once);
}

#[test]
fn a_query_of_concatenated_literals_is_not_formatted() {
    let source = "q = (\"--sql\\nselect a \" \"from t where b=%s\")\n";
    assert_eq!(format(source), source);
}

#[test]
fn a_query_past_max_tokens_is_neither_formatted_nor_linted() {
    const MAX_TOKENS: usize = 4096;
    let sum = |terms: usize| vec!["a"; terms].join("+");
    let short = format!("q = \"\"\"--sql\nselect {}\"\"\"\n", sum(2));
    assert_ne!(format(&short), short);
    let long = format!(
        "q = \"\"\"--sql\nselect {}\"\"\"\n",
        sum(MAX_TOKENS / 2 + 1)
    );
    assert_eq!(format(&long), long);
    let distinct = format!(
        "q = \"--sql\\nselect distinct(a), {} from t\"\n",
        sum(MAX_TOKENS / 2)
    );
    assert_eq!(lint(&distinct), []);
}

#[test]
fn a_query_sqruff_panics_on_is_not_formatted() {
    let source = format!(
        "q = \"\"\"--sql\nSELECT * FROM t AS x({}--c\n,)\"\"\"\n",
        "a".repeat(80)
    );
    assert_eq!(format(&source), source);
}

#[test]
fn a_query_whose_fix_moves_more_than_whitespace_stays() {
    let placeholder = "q = \"\"\"--sql\nselect __sqlty_0__,%s from t\"\"\"\n";
    assert_eq!(format(placeholder), placeholder);
    let comment = "q = \"\"\"--sql\nselect a -- c\n, b from t\"\"\"\n";
    assert_eq!(format(comment), comment);
}

fn checked(source: &str, parsed: bool) -> Vec<(String, usize)> {
    let options = Options::new("postgres", None, None, false).expect("the options parse");
    let rules =
        RuleConfig::from_overrides(Some([("sqruff".to_string(), "warn".to_string())].into()))
            .expect("the rules parse");
    let coerce = HashSet::new();
    let settings = rows::Settings {
        options: &options,
        rules: &rules,
        index: None,
        module: None,
        coerce: &coerce,
    };
    let pipeline = Pipeline {
        settings: &settings,
        dialect: "postgres",
        has_schema: false,
        helpers: None,
        variants: None,
        project: None,
    };
    let module = parsed
        .then(|| Source::new(source, (3, 14)).map(Arc::new))
        .flatten();
    let found = check_module(source, module.as_ref(), &pipeline);
    suppressed(source, module.as_ref(), found, &rules)
        .diagnostics
        .into_iter()
        .map(|reported| (reported.diagnostic.message, reported.diagnostic.line))
        .collect()
}

#[test]
fn a_module_check_lints_its_queries_and_drops_what_comments_ignore() {
    let source =
        "q = \"--sql\\nselect a from t t1\"\nr = \"--sql\\nselect a from t t1\"  # sqlty: ignore\n";
    for parsed in [true, false] {
        assert_eq!(
            checked(source, parsed),
            [(
                "AL05: Alias 'T1' is never used in SELECT statement. (postgres)".to_string(),
                1
            )],
            "parsed: {parsed}"
        );
    }
}

fn project_of(files: &[(&str, &str)]) -> std::path::PathBuf {
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(files, &mut hasher);
    std::env::temp_dir().join(format!(
        "sqlty-sqruff-{}-{:x}",
        std::process::id(),
        std::hash::Hasher::finish(&hasher)
    ))
}

fn lint_in(files: &[(&str, &str)], source: &str) -> Vec<(&'static str, String)> {
    let project = project_of(files);
    std::fs::create_dir_all(&project).expect("the directory is created");
    for (name, text) in files {
        std::fs::write(project.join(name), text).expect("the file is written");
    }
    let found = lint_source(source, "postgres", &style(), Some(&project))
        .into_iter()
        .map(|found| (found.code, found.message))
        .collect();
    std::fs::remove_dir_all(&project).expect("the directory is removed");
    found
}

const UNUSED_ALIAS: &str = "q = \"--sql\\nselect a from t t1 group by 1 order by a\"\n";

#[test]
fn a_project_without_a_sqruff_configuration_gets_the_core_rules() {
    let codes: Vec<_> = lint_in(&[], UNUSED_ALIAS)
        .into_iter()
        .map(|(code, _)| code)
        .collect();
    assert_eq!(codes, ["AL05", "AM06"]);
}

#[test]
fn exclude_rules_is_read_as_a_list_too() {
    let config = "[sqruff]\nexclude_rules = [\"AL05\"]\n";
    assert_eq!(
        lint_in(&[("sqruff.toml", config)], UNUSED_ALIAS),
        [("AM06", "Inconsistent column references in 'GROUP BY/ORDER BY' clauses. (postgres, sqruff.toml)".to_string())]
    );
}

#[test]
fn a_sqruff_configuration_sqruff_cannot_read_falls_back_to_the_defaults() {
    let config = "[sqruff]\nexclude_rules = AM06\n[sqruff:rules:capitalisation.keywords]\n\
                  capitalisation_policy = 1\n";
    let files = [(".sqruff.ini", config)];
    assert_eq!(
        lint_in(&files, UNUSED_ALIAS),
        [
            (
                "AL05",
                "Alias 'T1' is never used in SELECT statement. (postgres)".to_string()
            ),
            (
                "AM06",
                "Inconsistent column references in 'GROUP BY/ORDER BY' clauses. (postgres)"
                    .to_string()
            )
        ]
    );
    let [warning] = &sqlty_format::warnings("postgres", &project_of(&files))[..] else {
        panic!("one warning")
    };
    assert!(warning
        .ends_with("sqruff cannot build its rules from the configuration, so its defaults apply"));
}

#[test]
fn toml_rules_outside_the_core_table_are_warned_about() {
    let files = [("sqruff.toml", "[sqruff]\nrules = \"ST02\"\n")];
    assert_eq!(lint_in(&files, UNUSED_ALIAS), lint_in(&[], UNUSED_ALIAS));
    let [warning] = &sqlty_format::warnings("postgres", &project_of(&files))[..] else {
        panic!("one warning")
    };
    assert!(warning.contains("sqruff cannot read it, so its defaults apply"));
}

#[test]
fn the_configuration_names_its_files_and_rules_and_what_it_ignores() {
    let project =
        std::env::temp_dir().join(format!("sqlty-sqruff-described-{}", std::process::id()));
    std::fs::create_dir_all(&project).expect("the directory is created");
    std::fs::write(project.join(".sqlfluff"), "[sqlfluff:rules]\nx = 1\n").expect("written");
    std::fs::write(
        project.join("sqruff.toml"),
        "[sqruff.core]\ndialect = \"mysql\"\nrules = \"core,ST02\"\nexclude_rules = \"AL05\"\n",
    )
    .expect("written");
    let found = configuration("postgres", Some(&project));
    lint_source(UNUSED_ALIAS, "postgres", &style(), Some(&project));
    let warned = sqlty_format::warnings("postgres", &project);
    configuration("mysql", Some(&project));
    let mysql_warned = sqlty_format::warnings("mysql", &project);
    let unread = configuration("postgres", Some(&project.join("missing")));
    std::fs::write(project.join("sqruff.toml"), "[sqruff\n").expect("written");
    let broken = configuration("duckdb", Some(&project));
    let broken_warned = sqlty_format::warnings("duckdb", &project);
    std::fs::remove_dir_all(&project).expect("the directory is removed");
    assert_eq!(
        found,
        Configuration {
            files: vec![".sqlfluff".to_string(), "sqruff.toml".to_string()],
            rules: "core,ST02".to_string(),
            exclude_rules: "AL05,layout".to_string(),
        }
    );
    let mine = |warnings: Vec<String>| -> Vec<String> {
        let project = project.display().to_string();
        warnings
            .into_iter()
            .filter(|warning| warning.starts_with(&project))
            .map(|warning| warning.replacen(&project, "", 1))
            .collect()
    };
    assert_eq!(mysql_warned, Vec::<String>::new());
    assert_eq!(
        mine(warned),
        [
            "/sqruff.toml: sqruff dialect = mysql is ignored; queries are linted as postgres, the \
          dialect of their database"
                .replace('/', std::path::MAIN_SEPARATOR_STR)
        ]
    );
    assert_eq!(unread, configuration("postgres", None));
    assert_eq!(broken, configuration("duckdb", None));
    let [broken_warned] = &mine(broken_warned)[..] else {
        panic!("one warning")
    };
    assert!(broken_warned.contains("sqruff.toml: sqruff cannot read it, so its defaults apply"));
}

#[test]
fn a_configuration_of_rule_options_only_keeps_the_core_rules() {
    let config = "[sqruff:rules:capitalisation.keywords]\ncapitalisation_policy = lower\n";
    let source = "q = \"--sql\\nSELECT a from t t1\"\n";
    let codes: Vec<_> = lint_in(&[(".sqruff", config)], source)
        .into_iter()
        .map(|(code, _)| code)
        .collect();
    assert_eq!(codes, ["CP01", "AL05"]);
}

#[test]
fn a_remembered_query_reports_at_its_new_position() {
    let grouped = "\"\"\"--sql\nselect a from t\ngroup by 1 order by a\"\"\"";
    let plain = "\"\"\"--sql\nselect a from t\"\"\"";
    let before = format!("q = {grouped}\nr = {plain}\n");
    let after = format!("r = {plain}\nq = {grouped}\ns = {grouped}\n");
    assert_eq!(lint(&before), [("AM06", "order by a")]);
    let found = lint_source(&after, "postgres", &style(), None);
    let spans: Vec<_> = found.iter().map(|found| found.span.clone()).collect();
    let first = after.find("order by a").expect("q is in the source");
    let second = after.rfind("order by a").expect("s is in the source");
    assert_eq!(spans, [first..first + 10, second..second + 10]);
}

#[test]
fn a_placeholder_is_remembered_apart_from_text_of_the_same_length() {
    let aliased = "q = \"--sql\\nSELECT a FROM t AS pp\"\n";
    let placeholder = "q = \"--sql\\nSELECT a FROM t AS %s\"\n";
    assert_eq!(lint(aliased), [("AL05", "pp")]);
    assert_eq!(lint(placeholder), []);
    assert_eq!(lint(aliased), [("AL05", "pp")]);
}

#[test]
fn an_edit_lints_only_the_query_it_changed() {
    let query = |i: usize, limit: usize| {
        format!("q{i} = \"\"\"--sql\nselect a{i} from t\ngroup by 1 order by a{i} limit {limit}\"\"\"\n")
    };
    let source = |limit: usize| -> String {
        (0..200)
            .map(|i| query(i, if i == 100 { limit } else { 10 }))
            .collect()
    };
    let timed = |text: &str| {
        let start = std::time::Instant::now();
        assert_eq!(lint_source(text, "postgres", &style(), None).len(), 200);
        start.elapsed()
    };
    lint("q = \"--sql\\nselect 1\"\n");
    let all = timed(&source(10));
    let edited = (11..14)
        .map(|limit| timed(&source(limit)))
        .min()
        .expect("three edits");
    assert!(
        edited * 10 < all,
        "an edit took {edited:?}, all queries {all:?}"
    );
}

fn queries(range: std::ops::Range<usize>) -> String {
    range
        .map(|i| format!("q{i} = \"--sql\\nselect a{i} from t\"\n"))
        .collect()
}

fn timed(source: &str) -> std::time::Duration {
    let start = std::time::Instant::now();
    lint_source(source, "postgres", &style(), None);
    start.elapsed()
}

#[test]
fn a_linter_forgets_a_query_after_4096_others() {
    let first = queries(0..100);
    timed(&first);
    let remembered = timed(&first);
    timed(
        &(0..4096)
            .map(|i| format!("x{i} = \"--sql\\nx{i}\"\n"))
            .collect::<String>(),
    );
    let forgotten = timed(&first);
    assert!(
        forgotten > remembered * 5,
        "forgotten {forgotten:?}, remembered {remembered:?}"
    );
}

#[test]
fn a_query_over_8_kib_is_not_remembered() {
    let query = |bytes| {
        let columns = "a, ".repeat(200);
        format!(
            "q = \"--sql\\nselect {columns}'{}' from t\"\n",
            "a".repeat(bytes)
        )
    };
    let long = query(8500);
    let short = query(7000);
    timed(&long);
    timed(&short);
    let relinted = timed(&long);
    let remembered = timed(&short);
    assert!(
        relinted > remembered * 5,
        "over 8 KiB {relinted:?}, under {remembered:?}"
    );
}
