use crate::common::*;
use sqlty_python::checker::query_sites;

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
        style: style_or_default(style),
        untyped,
    };
    sqlty_python::checker::check_source(source, &options, rules, any_calls)
}

fn check_pg(source: &str) -> Vec<Diagnostic> {
    check_source(
        source,
        "postgres",
        None,
        &RuleConfig::default(),
        None,
        false,
        &[],
    )
}

fn of_rule(diags: &[Diagnostic], rule: Rule) -> Vec<&Diagnostic> {
    diags.iter().filter(|d| d.rule == rule).collect()
}

fn override_rule(rule: &str, severity: &str) -> RuleConfig {
    let overrides = HashMap::from([(rule.to_string(), severity.to_string())]);
    RuleConfig::from_overrides(Some(overrides)).unwrap()
}

#[test]
fn test_detects_stale_rewrite() {
    let diags = check_pg(r#"q = "--sql\nSELECT 1::INTEGER""#);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].rule, Rule::StaleRewrite);
}

#[test]
fn test_stale_rewrite_fix_imports_the_wrapper() {
    let options = Options {
        dialect: "postgres".parse().unwrap(),
        schema: None,
        style: style_or_default(None),
        untyped: false,
    };
    let diags = sqlty_python::checker::check_source_with_imports(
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
        let lines: Vec<usize> = of_rule(&check_pg(source), Rule::StaleRewrite)
            .iter()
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
        assert!(
            of_rule(&check_pg(source), Rule::StaleRewrite).is_empty(),
            "{source}"
        );
    }
}

#[test]
fn test_untyped_rows_are_stale_with_sentinel() {
    let source = r#"q = "--sql\nSELECT x, y FROM pairs""#;
    assert!(check_pg(source).is_empty());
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
    let diags = check_pg(r#"q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")"#);
    assert!(of_rule(&diags, Rule::StaleRewrite).is_empty());
    assert!(of_rule(&diags, Rule::InlineSqlComment).is_empty());
}

#[test]
fn test_detects_stale_type() {
    let diags = check_pg(r#"q = SQL[tuple[str]]("--sql\nSELECT id::INTEGER FROM t")"#);
    let narrow = of_rule(&diags, Rule::NarrowType);
    assert_eq!(narrow.len(), 1);
    assert!(narrow[0].message.contains("tuple[int]"));
}

#[test]
fn test_rule_override_ignore() {
    let source = r#"q = "--sql SELECT 1::INTEGER""#;
    for (name, rule) in [
        ("stale-rewrite", Rule::StaleRewrite),
        ("inline-sql-comment", Rule::InlineSqlComment),
    ] {
        let rules = override_rule(name, "ignore");
        let diags = check_source(source, "postgres", None, &rules, None, false, &[]);
        assert!(of_rule(&diags, rule).is_empty(), "{name}");
    }
}

#[test]
fn test_detects_inline_sql_comment() {
    for source in [
        r#"q = "--sql SELECT 1::INTEGER""#,
        r#"q = SQL[tuple[int]]("--sql SELECT 1::INTEGER")"#,
    ] {
        let diags = check_pg(source);
        let inline = of_rule(&diags, Rule::InlineSqlComment);
        assert_eq!(inline.len(), 1, "{source}");
        assert!(inline[0].message.contains("SQL comment"), "{source}");
    }
}

#[test]
fn test_check_with_alias_and_module_import_style() {
    for (source, style) in [
        (
            r#"q = Q[tuple[int]]("--sql\nSELECT 1::INTEGER")"#,
            "from sqlty import SQL as Q",
        ),
        (
            r#"q = sqlty.SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")"#,
            "import sqlty",
        ),
    ] {
        let diags = check_source(
            source,
            "postgres",
            None,
            &RuleConfig::default(),
            Some(style),
            false,
            &[],
        );
        assert!(of_rule(&diags, Rule::StaleRewrite).is_empty(), "{style}");
    }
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
    let with_any = check_source(
        source,
        "postgres",
        None,
        &RuleConfig::default(),
        None,
        false,
        &any,
    );
    assert_eq!(lines(with_any), [3]);
    assert_eq!(lines(check_pg(source)), [1, 2, 3]);
    let sites = query_sites(source, &ImportStyle::default(), &any);
    assert_eq!(sites.iter().map(|s| s.0).collect::<Vec<_>>(), [3]);
}

#[test]
fn test_skipped_and_unchecked_queries() {
    let source = "a = (\"--sql\\nSELECT 1 \"\n     f\"AS n{x}\")\nb = SQL[T](\"--sql\\nSELECT 1\" + x)\nc = r\"--sql\\nSELECT 1\"\n";
    let diags: Vec<(Rule, usize)> = check_pg(source)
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
    let diags = check_pg(source);
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].message,
        "SQL[tuple[int]] should be SQL[tuple[str]]"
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

#[test]
fn a_span_covers_the_escapes_its_text_is_written_with() {
    let (schema, _) =
        sqlty_sql::analyzer::load_schema_with_skipped("CREATE TABLE t (a INT);", "postgres");
    let source = "q = \"--sql\\nSELECT nop\\x65 FROM t\"\n";
    let found = check_source(
        source,
        "postgres",
        Some(&schema),
        &only(&[Rule::UnknownColumn]),
        None,
        false,
        &[],
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(&source[found[0].span.clone()], "nop\\x65");
}

#[test]
fn a_bare_carriage_return_ends_a_line() {
    let source = "import os\rx = 1\rQ = SQL[tuple[str]](\"--sql\\nSELECT 1 AS n\")\r";
    let found = check_pg(source);
    let lines: Vec<usize> = found.iter().map(|d| d.line).collect();
    assert_eq!(lines, [3], "{found:?}");
}

#[test]
fn mysql_markers_are_found_past_comments_and_prefixed_strings() {
    let source = "# it's \"--sql\nf = f\"--sql\\nx\" + br'--sql\\n\\'\"' + 'it\\'s' + u\"--sql\\nSELECT 1\"\nh = \"--sql\\nSELECT 2\"\n";
    let diags = check_source(
        source,
        "mysql",
        None,
        &only(&[Rule::MysqlSqlMarker]),
        None,
        false,
        &[],
    );
    let spans: Vec<&str> = of_rule(&diags, Rule::MysqlSqlMarker)
        .into_iter()
        .map(|d| &source[d.span.clone()])
        .collect();
    assert_eq!(spans, ["u\"--sql\\nSELECT 1\"", "\"--sql\\nSELECT 2\""]);
}

#[test]
fn the_row_type_is_the_first_type_argument_of_the_wrapper() {
    let q = "\"--sql\\nSELECT 1::INTEGER AS n\"";
    for source in [
        format!("q = SQL[tuple[str]]({q})\n"),
        format!("q = SQL[\n    tuple[str],\n]({q})\n"),
        format!("q = SQL[tuple[str], tuple[int, str]]({q})\n"),
    ] {
        let diags = check_pg(&source);
        let narrow = of_rule(&diags, Rule::NarrowType);
        assert_eq!(&source[narrow[0].span.clone()], "tuple[str]", "{source}");
        assert_eq!(
            narrow[0].message,
            "SQL[tuple[str]] should be SQL[tuple[int]]"
        );
    }
    let source = format!("b = SQL[B](SQL[C]({q}))\n");
    let diags = check_pg(&source);
    assert_eq!(
        of_rule(&diags, Rule::UncheckedQuery)[0].span,
        4..source.len() - 1
    );
}

#[test]
fn a_name_in_a_template_query_is_reported_on_the_whole_literal() {
    let (schema, _) = sqlty_sql::analyzer::load_schema_with_skipped(
        "CREATE TABLE users (id INTEGER);",
        "postgres",
    );
    let check = |source: &str| {
        let diags = check_source(
            source,
            "postgres",
            Some(&schema),
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        of_rule(&diags, Rule::UnknownColumn)
            .iter()
            .map(|d| source[d.span.clone()].to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        check("q = SQLTemplate[tuple[int]](t\"--sql\\nSELECT nope FROM users\")\n"),
        ["t\"--sql\\nSELECT nope FROM users\""]
    );
    assert_eq!(
        check("q = SQL[tuple[int]](\"--sql\\nSELECT nope \" \"FROM users\")\n"),
        ["nope"]
    );
}

fn row_type_findings(source: &str) -> Vec<(Rule, String)> {
    let (schema, _) = sqlty_sql::analyzer::load_schema_with_skipped(
        concat!(
            "CREATE TABLE t (n INT, s TEXT NOT NULL, ns TEXT, l TEXT[] NOT NULL, j JSONB,",
            " k TEXT NOT NULL CHECK (k IN ('a', 'b')), i INT NOT NULL CHECK (i IN (-1, 2)),",
            " d TEXT NOT NULL CHECK (d = 'Decimal'), o TEXT CHECK (o IN ('a', 'b')));",
        ),
        "postgres",
    );
    check_source(
        source,
        "postgres",
        Some(&schema),
        &RuleConfig::default(),
        None,
        false,
        &[],
    )
    .into_iter()
    .map(|d| (d.rule, d.message))
    .collect()
}

#[test]
fn a_wider_annotation_is_stale_and_a_narrower_one_narrow() {
    for (annotated, select, rule) in [
        ("tuple[str | None]", "s", Some(Rule::StaleType)),
        ("tuple[\"str | None\"]", "ns", None),
        ("tuple[object, typing.Any]", "n, s", Some(Rule::StaleType)),
        ("tuple[str, int]", "k, i", None),
        ("tuple[str]", "ns", Some(Rule::NarrowType)),
        ("tuple[int]", "n, s", Some(Rule::NarrowType)),
        ("tuple[int]", "k", Some(Rule::NarrowType)),
        ("tuple[int, list[str]]", "1::INTEGER, l", None),
        ("tuple[int, list[str]]", "1::INTEGER, s::TEXT[]", None),
        (
            "tuple[str, list[str]]",
            "1::INTEGER, l",
            Some(Rule::NarrowType),
        ),
        ("tuple[int[str]]", "1::INTEGER", Some(Rule::NarrowType)),
        (
            "tuple[int, list[str] | str]",
            "1::INTEGER, l",
            Some(Rule::StaleType),
        ),
        ("tuple[list[str] | list[int]]", "l", Some(Rule::StaleType)),
        ("tuple[int]", "1::INTEGER, l", Some(Rule::NarrowType)),
        ("tuple[dict[str, list[int]], int]", "j, 1::INTEGER", None),
        ("tuple[list[list[int]]]", "ARRAY[ARRAY[1]]", None),
        ("tuple[list[int]]", "l", None),
        ("tuple[set[str]]", "l", Some(Rule::NarrowType)),
        ("tuple[list[str], dict]", "j, j", None),
        ("tuple[list[dict[str, int]]]", "ARRAY[j]", None),
        ("tuple[int].T", "1", Some(Rule::NarrowType)),
        (
            "tuple[Decimal, Literal['Decimal'], int]",
            "1.5::NUMERIC, d, 1",
            None,
        ),
        ("tuple[Decimals]", "1.5::NUMERIC", Some(Rule::NarrowType)),
    ] {
        let source = format!(
            "from decimal import Decimal\nq = SQL[{annotated}](\"--sql\\nSELECT {select} FROM t\")\n"
        );
        let rules: Vec<Rule> = row_type_findings(&source)
            .into_iter()
            .map(|(rule, _)| rule)
            .collect();
        assert_eq!(rules, Vec::from_iter(rule), "{annotated} {select}");
    }
}

#[test]
fn a_literal_annotation_is_read_with_its_escapes_and_optional_row() {
    for (annotated, select, expected) in [
        (
            r"tuple[Literal['\n\r\t\'']]",
            "k",
            vec![(
                Rule::LiteralMismatch,
                r"SQL[tuple[Literal['\n\r\t\'']]] item 0 is Literal['\n\r\t\''] but its query column can be 'a', 'b'",
            )],
        ),
        (
            r#"tuple[Decimal, Literal["a\"Decimal"]]"#,
            "1.5::NUMERIC, d",
            vec![(
                Rule::LiteralMismatch,
                r#"SQL[tuple[Decimal, Literal["a\"Decimal"]]] item 1 is Literal["a\"Decimal"] but its query column can be 'Decimal'"#,
            )],
        ),
        (
            "Optional[tuple[Literal['a']]]",
            "k",
            vec![
                (
                    Rule::OptionalRow,
                    "SQL[Optional[tuple[Literal['a']]]] should be SQL[tuple[Literal['a']]]: a row is never None",
                ),
                (
                    Rule::LiteralMismatch,
                    "SQL[tuple[Literal['a']]] item 0 is Literal['a'] but its query column can be 'b'",
                ),
            ],
        ),
        (
            "tuple[Optional[Literal['a']]]",
            "o",
            vec![(
                Rule::LiteralMismatch,
                "SQL[tuple[Literal['a'] | None]] item 0 is Literal['a'] | None but its query column can be 'b'",
            )],
        ),
        (
            "tuple[Literal[1]]",
            "i",
            vec![(
                Rule::LiteralMismatch,
                "SQL[tuple[Literal[1]]] item 0 is Literal[1] but its query column can be -1, 2",
            )],
        ),
        (
            "tuple[Literal[1.5]]",
            "1::INTEGER",
            vec![(
                Rule::NarrowType,
                "SQL[tuple[Literal[1.5]]] should be SQL[tuple[int]]",
            )],
        ),
    ] {
        let source = format!(
            "from decimal import Decimal\nq = SQL[{annotated}](\"--sql\\nSELECT {select} FROM t\")\n"
        );
        let expected: Vec<(Rule, String)> = expected
            .into_iter()
            .map(|(rule, message)| (rule, message.to_string()))
            .collect();
        assert_eq!(row_type_findings(&source), expected, "{annotated}");
    }
    let unparsed: Vec<Rule> =
        row_type_findings("q = SQL[tuple[int]](\"--sql\\nSELECT * FROMM t\")\n")
            .into_iter()
            .map(|(rule, _)| rule)
            .collect();
    assert_eq!(unparsed, [Rule::UnparsedQuery, Rule::SelectStar]);
    assert_eq!(
        sqlty_python::checker::select_star_finding("SELECT * FROMM t", "postgres", true)
            .map(|(rule, _)| rule),
        Some(Rule::SelectStar)
    );
    let raw = row_type_findings("q = SQL[tuple[int]](rt\"--sql\\nSELECT 1\")\n");
    assert_eq!(
        raw,
        [(
            Rule::TstringSkipped,
            "t-string with --sql prefix skipped (raw t-strings are not read as queries)"
                .to_string()
        )]
    );
}

#[test]
fn a_wrapper_call_is_reported_on_the_line_it_starts() {
    let source = concat!(
        "q = SQL[tuple[str]](\"\"\"--sql\n",
        "SELECT 1\"\"\")\n",
        "r = SQL[tuple[str]](\n",
        "    \"-- sql\\nSELECT 2\",\n",
        ")\n",
        "s = SQL[tuple[str]](\"plain\")\n",
    );
    let lines: Vec<(usize, Rule)> = check_pg(source).iter().map(|d| (d.line, d.rule)).collect();
    assert_eq!(
        lines,
        [
            (1, Rule::NarrowType),
            (3, Rule::NarrowType),
            (6, Rule::UnparsedQuery)
        ]
    );
}

#[test]
fn a_literal_column_is_its_class_and_a_query_with_no_type_says_why() {
    let (schema, _) = sqlty_sql::analyzer::load_schema_with_skipped(
        "CREATE TABLE t (b BOOLEAN NOT NULL CHECK (b IN (TRUE)));",
        "postgres",
    );
    let messages = |source: &str| -> Vec<String> {
        let found = check_source(
            source,
            "postgres",
            Some(&schema),
            &RuleConfig::default(),
            None,
            false,
            &[],
        );
        found.into_iter().map(|d| d.message).collect()
    };
    assert_eq!(
        messages("from sqlty import SQL\nq = SQL[tuple[str]](\"--sql\\nSELECT b FROM t\")\n"),
        ["SQL[tuple[str]] should be SQL[tuple[bool]]"]
    );
    assert_eq!(
        messages("from sqlty import SQL, UNTYPED\nq = SQL[UNTYPED](\"--sql\\nSET x = 1\")\n"),
        ["SQL[UNTYPED] has no inferable row type: cast it to a type"]
    );
}

#[test]
fn a_skipped_string_is_a_site_named_by_its_rule() {
    let sites = query_sites(
        "a = f\"--sql\\nSELECT {x}\"\nb = \"--sql\\nSELECT 1\"\n",
        &ImportStyle::default(),
        &[],
    );
    let named: Vec<(usize, &str)> = sites
        .iter()
        .map(|(line, kind, _)| (*line, kind.name()))
        .collect();
    assert_eq!(named, [(1, "fstring-skipped"), (2, "query")]);
}
