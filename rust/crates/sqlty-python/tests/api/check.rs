use crate::common::*;
use sqlty_python::check::*;
use sqlty_python::rows::{Found, Settings};

fn crash(text: &str, rules: &[(&str, &str)]) -> Vec<Diagnostic> {
    run_module(text, rules, false)
        .diagnostics
        .into_iter()
        .map(|reported| reported.diagnostic)
        .collect()
}

fn run_module(text: &str, rules: &[(&str, &str)], parsed: bool) -> Found {
    let options = Options::new("postgres", None, None, false).unwrap();
    let rules = RuleConfig::from_overrides(Some(
        rules
            .iter()
            .map(|(rule, severity)| (rule.to_string(), severity.to_string()))
            .collect(),
    ))
    .unwrap();
    let coerce = HashSet::new();
    let settings = Settings {
        options: &options,
        rules: &rules,
        index: None,
        module: None,
        coerce: &coerce,
    };
    let lint = |_: &str| -> Vec<Lint> { panic!("lint {}", 1) };
    let run = Run {
        settings: &settings,
        has_schema: parsed,
        lint: &lint,
        helpers: None,
        variants: None,
    };
    let source = parsed
        .then(|| Source::new(text, (3, 14)).map(Arc::new))
        .flatten();
    module(text, source.as_ref(), &run)
}

#[test]
fn a_panic_becomes_an_internal_error() {
    let found = crash("q = 1\n", &[("sqruff", "warn")]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rule, Rule::InternalError);
    assert_eq!(found[0].severity, Severity::Error);
    assert_eq!(
        found[0].message,
        format!(
            "sqlty crashed checking this file: lint 1; please report it at {}",
            sqlty_python::report::issue_url("lint 1")
        )
    );
    let ignored = [("sqruff", "warn"), ("internal-error", "ignore")];
    assert!(crash("q = 1\n", &ignored).is_empty());
    assert!(crash("q = 1\n", &[]).is_empty());
}

#[test]
fn a_marked_query_a_driver_runs_is_reported_once() {
    let rules = |text: &str| -> Vec<Rule> {
        let found = run_module(text, &[], true);
        found
            .diagnostics
            .iter()
            .map(|reported| reported.diagnostic.rule)
            .collect()
    };
    let call =
        "import psycopg\ndef f(cur: psycopg.Cursor, x):\n    cur.execute(\"--sql\\nSELEC 1\"";
    assert_eq!(
        rules(&format!("{call})\n    s = \"a\" f\"{{x:{{x}}b}}\"\n")),
        [Rule::UnparsedQuery]
    );
    assert_eq!(
        rules(&format!("{call} f\"{{x:{{x}}b}}\")\n")),
        [Rule::FstringSkipped]
    );
}

fn checked(text: &str, rules: &RuleConfig, lint: &dyn Fn(&str) -> Vec<Lint>) -> Vec<String> {
    let (schema, _) = sqlty_sql::analyzer::load_schema_with_skipped(
        "CREATE TABLE t (id INT NOT NULL, b BYTEA NOT NULL, at TIME NOT NULL, c CHAR(3) NOT NULL, k CHAR(3) NOT NULL CHECK (k IN ('a')), r INT NOT NULL CHECK (r IN (1, 2)));",
        "postgres",
    );
    let options = Options::new("postgres", Some(&schema), None, false).unwrap();
    let coerce = HashSet::new();
    let settings = Settings {
        options: &options,
        rules,
        index: None,
        module: None,
        coerce: &coerce,
    };
    let run = Run {
        settings: &settings,
        has_schema: true,
        lint,
        helpers: None,
        variants: None,
    };
    let source = Source::new(text, (3, 14)).map(Arc::new);
    module(text, source.as_ref(), &run)
        .diagnostics
        .into_iter()
        .map(|reported| {
            format!(
                "{}:{} {}",
                reported.diagnostic.line,
                reported.diagnostic.rule.name(),
                reported.diagnostic.message
            )
        })
        .collect()
}

type Case<'a> = (
    &'a str,
    String,
    &'a RuleConfig,
    &'a dyn Fn(&str) -> Vec<Lint>,
    &'a [&'a str],
);

#[test]
fn each_check_reports_only_what_its_rules_ask_for() {
    let all = RuleConfig::from_overrides(None).unwrap();
    let none = |_: &str| Vec::new();
    let lint = |_: &str| {
        vec![Lint {
            message: "LT01: spacing".into(),
            span: 0..1,
            query_start: 0,
        }]
    };
    let warn = |on: &[Rule]| {
        let overrides = Rule::ALL.into_iter().map(|rule| {
            (
                rule.name().to_string(),
                if on.contains(&rule) { "warn" } else { "ignore" }.to_string(),
            )
        });
        RuleConfig::from_overrides(Some(overrides.collect())).unwrap()
    };
    let (sqruff, first, unparsed) = (
        warn(&[Rule::Sqruff]),
        warn(&[Rule::FirstRowOfMany]),
        warn(&[Rule::Sqruff, Rule::UnparsedQuery]),
    );
    let head = "import datetime\nimport psycopg\nfrom typing import Annotated, Any, TypedDict\nfrom sqlty import SQL\nclass P(TypedDict):\n    a: int\n";
    let cases: Vec<Case<'_>> = vec![
        ("names", format!("{head}x = MySQL[int, P](\"SELECT 1\")\ny = SQL[int](\"SELECT 1\")\nz = foo.SQL[int, P](\"SELECT 1\")\nq = SQL[Any, P](\"SELECT %(a)s\")\ndef f():\n    r = SQL[Any, P](\"SELECT %(a)s\")\n"), &all, &none, &["8:narrow-type SQL[int] should be SQL[tuple[int]]: a row is never a single value", "9:narrow-type SQL[int] should be SQL[tuple[int]]: a row is never a single value"]),
        ("any", format!("{head}q = SQL[\"Any\"](\"SELECT 1\")\nr = SQL[\"(\"](\"SELECT 1\")\ns = SQL[Annotated[Any, 1]](\"SELECT 1\")\nu = SQL[Annotated[Any]](\"SELECT 1\")\n"), &all, &none, &["10:unchecked-row-type row type Annotated[Any] is Annotated, which sqlty cannot check against the query"]),
        ("types", format!("{head}def f(cur: psycopg.Cursor):\n    cur.execute(\"SELECT id FROM t WHERE b = %s AND at = %s\", (b\"x\", datetime.time(1)))\n    cur.execute(\"SELECT id FROM t WHERE b = %s AND at = %s\", (1, 2))\n    cur.execute(\"SELECT id FROM t WHERE c = %s\", (1,))\n    cur.execute(\"\")\n    cur.execute(\"SELECT %(a)s\", {{\"a\": 1, \"a\": 2}})\n"), &all, &none, &["9:param-type-mismatch parameter 1 expects bytes, got int", "9:param-type-mismatch parameter 2 expects datetime.time, got int", "10:param-type-mismatch parameter 1 expects str, got int"]),
        ("declared", format!("{head}q = SQL[Any, P](\"SELEC\")\nr = SQL[Any, P | None](\"SELECT 1\")\ns = SQL[int](\"\")\n"), &all, &none, &["7:unparsed-query query does not parse: Expected: an SQL statement, found: SELEC at Line: 1, Column: 1", "8:params-type-mismatch P.a is not a query parameter"]),
        ("off", format!("{head}def f(cur: psycopg.Cursor):\n    cur.execute(\"SELECT %s\", (1, 2))\nq = SQL[Any, P](\"SELECT nope\")\n"), &sqruff, &lint, &["1:sqruff LT01: spacing"]),
        ("unparsed", "q = \"--sql\\nSELEC 1\"\nx = (\n".into(), &unparsed, &lint, &["1:unparsed-query query does not parse: Expected: an SQL statement, found: SELEC at Line: 1, Column: 1", "1:sqruff LT01: spacing"]),
        ("unchecked rows", format!("{head}x = SQL[Any, P, int](\"SELECT 1\")\ny = SQL[Any, P](q)\nz = SQL[\"Any\"](q)\nw = SQL[\"(\"](q)\nv = SQL[Annotated[Any, 1]](q)\nu = SQL[Annotated[Any]](q)\n"), &all, &none, &[]),
        ("helper", format!("{head}def run(query: Annotated[str, SQL]) -> None:\n    pass\nrun(\"\")\nrun(\"SELECT 1\")\n"), &all, &none, &[]),
        ("declared literals", format!("{head}from typing import Literal, Optional\nclass Q(TypedDict):\n    k: Literal['a  ', 1]\nq = SQL[Any, Q](\"SELECT id FROM t WHERE k = %(k)s\")\nr = SQL[Any, Optional[P]](\"SELECT 1\")\n"), &all, &none, &["10:params-type-mismatch Q.k is Literal['a  ', 1] but query parameter 'k' is never 1", "11:params-type-mismatch P.a is not a query parameter"]),
        ("rows", format!("{head}q = SQL[tuple[int]](\"UPDATE t SET id = 1\")\n"), &first, &none, &[]),
    ];
    for (name, text, rules, lint, expected) in cases {
        assert_eq!(checked(&text, rules, lint), expected, "{name}");
    }
    let source = Source::new("import sqlty\nfrom typing import Any\nq = sqlty.SQL[Any](\"SELECT 1\")\nr = MySQL[Any](\"SELECT 1\")\n", (3, 14)).unwrap();
    assert_eq!(any_calls(&source, &style_or_default(None)), [40]);
}

#[test]
fn a_bound_parameter_keeps_the_json_shape_of_a_column_it_cannot_make_null() {
    let all = RuleConfig::from_overrides(None).unwrap();
    let none = |_: &str| Vec::new();
    let text = |row: &str| {
        format!("from typing import Annotated, LiteralString, TypedDict\nfrom sqlty import SQL\ndef fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /, **params: object) -> list[T]: ...\nclass R(TypedDict):\n    a: {row}\n    n: int\nrows = fetch_all(\"SELECT json_build_array(r) AS a, COALESCE(%(p)s, 0) AS n FROM t\", R, p=5)\n")
    };
    assert_eq!(checked(&text("list[int]"), &all, &none), [] as [&str; 0]);
    assert_eq!(
        checked(&text("dict[str, int]"), &all, &none),
        ["7:json-shape-mismatch R.a is dict[str, int] but query column 'a' builds JSON that does not fit: a is dict[str, int] but the query builds an array"]
    );
}
