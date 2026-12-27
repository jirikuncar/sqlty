use crate::common::*;
use sqlty_python::options::Options;
use sqlty_python::rewriter::rewrite_source_with;
use sqlty_sql::analyzer::SchemaData;

fn rewrite_source(
    source: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
    style: Option<&str>,
    untyped: bool,
) -> String {
    let options = Options {
        dialect: dialect.parse().unwrap(),
        schema,
        style: style_or_default(style),
        untyped,
        own: Vec::new(),
    };
    rewrite_source_with(source, &options, false)
}

fn rewrite_pg(source: &str) -> String {
    rewrite_source(source, "postgres", None, None, false)
}

fn strip_source(source: &str, style: Option<&str>) -> String {
    sqlty_python::rewriter::strip_source(source, &style_or_default(style))
}

#[test]
fn rewriting_adds_the_row_type_and_stripping_takes_it_back() {
    for (source, rewritten) in [
        (
            r#"q = "--sql\nSELECT 1::INTEGER""#,
            "from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER\")",
        ),
        (
            r#"q = "--sql\nSELECT 1::INTEGER, 'a'::TEXT""#,
            "from sqlty import SQL\nq = SQL[tuple[int, str]](\"--sql\\nSELECT 1::INTEGER, 'a'::TEXT\")",
        ),
        ("x = 1", "x = 1"),
    ] {
        assert_eq!(rewrite_pg(source), rewritten);
        assert_eq!(strip_source(&rewrite_pg(source), None), source);
    }
}

#[test]
fn test_rewrite_idempotent() {
    let source = r#"q = "--sql\nSELECT 1::INTEGER""#;
    let once = rewrite_pg(source);
    let twice = rewrite_pg(&once);
    assert_eq!(once, twice);
}

#[test]
fn test_concatenated_strings_roundtrip() {
    let source = "q = (\"--sql\\nSELECT 1::INTEGER \"  # c\n     'AS n')\n";
    let rewritten = rewrite_pg(source);
    assert_eq!(
        rewritten,
        "from sqlty import SQL\nq = (SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER \"  # c\n     'AS n'))\n"
    );
    assert_eq!(strip_source(&rewritten, None), source);
}

#[test]
fn test_lexing_gaps_keep_statements_apart() {
    let query = "q = \"--sql\\nSELECT 1::INTEGER AS n\"\n\"\"\"Attribute doc.\"\"\"\n";
    let wrapped =
        "q = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS n\")\n\"\"\"Attribute doc.\"\"\"\n";
    let call = "q = SQL[tuple[int]](\n    \"--sql\\nSELECT 1::INTEGER \"\n    \"AS n\"\n)\n";
    let stripped = "q = (\n    \"--sql\\nSELECT 1::INTEGER \"\n    \"AS n\"\n)\n";
    for prefix in [
        "x = f\"{\"(\"}\"\n",
        "x = 1 if\"(\" else 2\n",
        "def f():\n    return\"(\"\n",
        "x = \"a\\\r\nb(\"\n",
        "x = f'{x:>{w}}' + f\"{d['(']!r}\" + f\"{{(\"\n",
        "x = t\"{f'{\"[\"}'}\"\n",
        "x = f\"\"\"{x  # (\n}\"\"\"\n",
        "x = f\"\"\"{x:\n}\"\"\"\n",
        "x = \"\"\"a \" ) '' \"\"\" + '''x'' ' ''' + \"a\\\\\" + 'a\\'('\n",
        "x = \"a(\n",
    ] {
        let rewritten = rewrite_pg(&format!("{prefix}{query}"));
        assert!(
            rewritten.ends_with(&format!("{prefix}{wrapped}")),
            "{rewritten}"
        );
        assert_eq!(
            strip_source(&format!("{prefix}{call}"), None),
            format!("{prefix}{stripped}")
        );
    }
}

#[test]
fn only_top_level_imports_of_sqlty_bind_the_wrapper() {
    let added = |imports: &str| {
        let source = format!("{imports}q = \"--sql\\nSELECT 1::INTEGER\"\n");
        let rewritten = rewrite_source(&source, "postgres", None, None, false);
        rewritten.matches("from sqlty import").count() > source.matches("from sqlty import").count()
    };
    for found in [
        "from sqlty import SQL, UNTYPED  # c\n",
        "from sqlty import (\n    A,  # )\n    SQL,\n)\n",
        "x = 1; from sqlty import *\n",
    ] {
        assert!(!added(found), "{found}");
    }
    for missed in [
        "from sqlty import SQL as Q, UNTYPED  # c\n",
        "from sqlty import (\n    A,  # )\n    B as C,\n)\n",
        "from sqlty import (\n    SQL as Q,\n)\n",
        "x = 1\nif x: pass; from sqlty import SQL\n",
        "if x:\n    pass\nelse: pass; from sqlty import SQL\n",
        "if x:\n    from sqlty import SQL\n",
        "'''\nfrom sqlty import SQL\n'''\n",
    ] {
        assert!(added(missed), "{missed}");
    }
    let style = Some("from sqlty import SQL as Q");
    let source = "from sqlty import (\n    SQL as Q,\n)\nq = \"--sql\\nSELECT 1::INTEGER\"\n";
    let rewritten = rewrite_source(source, "postgres", None, style, false);
    assert_eq!(
        rewritten.matches("from sqlty import").count(),
        1,
        "{rewritten}"
    );
    assert!(rewritten.contains("Q[tuple[int]]("), "{rewritten}");
}

#[test]
fn test_imports_after_a_long_line() {
    let long = ["1"; 50_000].join("+");
    let source = format!(
        "x = {long}\nx = {long}; from sqlty import SQL\nq = \"--sql\\nSELECT 1::INTEGER\"\n"
    );
    let rewritten = rewrite_source(&source, "postgres", None, None, false);
    assert!(rewritten.ends_with("q = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER\")\n"));
    assert_eq!(rewritten.matches("from sqlty import").count(), 1);
}

#[test]
fn test_import_in_compound_statement_line_is_not_top_level() {
    let source = "from typing import TYPE_CHECKING\nif TYPE_CHECKING: pass; from sqlty import SQL\nq = \"--sql\\nSELECT 1::INTEGER\"\n";
    let rewritten = rewrite_pg(source);
    assert!(
        rewritten.starts_with("from sqlty import SQL\nfrom typing"),
        "{rewritten}"
    );
    assert_eq!(strip_source(&rewritten, None), source);
}

#[test]
fn imports_joined_to_a_future_line_strip_away() {
    for future in [
        "from __future__ import annotations",
        "from __future__ import annotations; from __future__ import division",
    ] {
        let source = format!("{future}; q = \"--sql\\nSELECT 1::INTEGER\"\r\n");
        let rewritten = rewrite_pg(&source);
        assert!(
            rewritten.starts_with(&format!("{future}; from sqlty import SQL; q = SQL[")),
            "{rewritten}"
        );
        assert_eq!(strip_source(&rewritten, None), source);
    }
}

#[test]
fn test_crlf_inserted_lines() {
    for (source, expected) in [
        (
            "q = \"--sql\\nSELECT NOW()::TIMESTAMP\"\r\n",
            "import datetime\r\nfrom sqlty import SQL\r\nq = SQL[",
        ),
        (
            "\"\"\"Doc.\"\"\"\r\nq = \"--sql\\nSELECT 1::INTEGER\"",
            "\"\"\"Doc.\"\"\"\r\nfrom sqlty import SQL\r\nq = SQL[",
        ),
        (
            "\"\"\"Doc.\"\"\"\r\nq = \"--sql\\nSELECT 1::INTEGER\"\r\n",
            "\"\"\"Doc.\"\"\"\r\nfrom sqlty import SQL\r\nq = SQL[",
        ),
    ] {
        let rewritten = rewrite_pg(source);
        assert!(rewritten.starts_with(expected), "{rewritten:?}");
        assert_eq!(strip_source(&rewritten, None), source);
    }
    let compound = keep_lines("def f():\r\n    pass\r\nq = \"--sql\\nSELECT 1::INTEGER\"\r\n");
    assert!(
        compound.starts_with("from sqlty import SQL\r\ndef f():"),
        "{compound:?}"
    );
}

#[test]
fn test_existing_sqlty_imports_round_trip() {
    let imports = |text: &str| text.matches("from sqlty import").count();
    for (source, untyped, added) in [
        ("from sqlty import SQL, UNTYPED\n", true, 0),
        ("from sqlty import *\n", true, 0),
        ("from sqlty import (\n    SQL,  # c\n)\n", false, 0),
        ("from sqlty import SQL as S\n", false, 1),
        ("from sqlty import (\n    UNTYPED,  # c\n)\n", false, 1),
        ("from sqlty import UNTYPED; x = 1\n", false, 1),
        ("\"\"\"from sqlty import SQL\"\"\"\n", false, 1),
    ] {
        let query = if untyped {
            "SELECT x, y FROM pairs"
        } else {
            "SELECT 1::INTEGER"
        };
        let original = format!("{source}q = \"--sql\\n{query}\"\n");
        let rewritten = rewrite_source(&original, "postgres", None, None, untyped);
        assert_eq!(
            imports(&rewritten),
            imports(&original) + added,
            "{rewritten}"
        );
        assert_eq!(strip_source(&rewritten, None), original, "{rewritten}");
    }
}

#[test]
fn test_strip_preserves_manual() {
    let source = r#"q = SQL[int]("SELECT 1")"#;
    assert_eq!(strip_source(source, None), source);
}

#[test]
fn strip_unwraps_only_marked_queries() {
    for managed in [
        "--sql SELECT 1",
        "--sql\\nSELECT 1",
        "--sql\nSELECT 1",
        "--sql\\r\\nSELECT 1",
        "-- sql\\nSELECT 1",
        "-- sql\nSELECT 1",
    ] {
        let source = format!("q = SQL[int](\"\"\"{managed}\"\"\")");
        let stripped = strip_source(&source, None);
        assert_eq!(stripped, format!("q = \"\"\"{managed}\"\"\""), "{managed}");
    }
    for unmanaged in ["-- sql query for users", "SELECT 1", "custom query"] {
        let source = format!("q = SQL[int](\"{unmanaged}\")");
        assert_eq!(strip_source(&source, None), source, "{unmanaged}");
    }
}

#[test]
#[rustfmt::skip]
fn test_rewrite_and_strip_per_import_style() {
    let original = r#"q = "--sql\nSELECT 1::INTEGER""#;
    for (style, wrapper, import) in [
        (None, "SQL", "from sqlty import SQL"),
        (Some("from sqlty import SQL as Q"), "Q", "from sqlty import SQL as Q"),
        (Some("import sqlty"), "sqlty.SQL", "import sqlty"),
        (Some("import sqlty as sy"), "sy.SQL", "import sqlty as sy"),
    ] {
        let rewritten = rewrite_source(original, "postgres", None, style, false);
        assert_eq!(
            rewritten,
            format!("{import}\nq = {wrapper}[tuple[int]](\"--sql\\nSELECT 1::INTEGER\")")
        );
        assert_eq!(strip_source(&rewritten, style), original, "{import}");
    }
}

#[test]
fn test_untyped_sentinel_per_import_style() {
    let source = r#"q = "--sql\nSELECT x, y FROM pairs""#;
    for (style, expected) in [
        (
            None,
            "from sqlty import SQL\nfrom sqlty import UNTYPED\nq = SQL[UNTYPED](\"--sql\\nSELECT x, y FROM pairs\")",
        ),
        (
            Some("import sqlty as sy"),
            "import sqlty as sy\nq = sy.SQL[sy.UNTYPED](\"--sql\\nSELECT x, y FROM pairs\")",
        ),
    ] {
        let result = rewrite_source(source, "postgres", None, style, true);
        assert_eq!(result, expected);
        assert_eq!(strip_source(&result, style), source);
    }
}

#[test]
fn test_sources_that_are_not_typed_sql_stay_unchanged() {
    for source in [
        "x = 42\nname = \"hello\"",
        r#"q = "--sql\nSELECT x, y FROM pairs""#,
        "a = f\"--sql\\nSELECT {x}::INTEGER\"\nb = r\"--sql\\nSELECT 1::INTEGER\"",
        r#"q = "--sql SELECT 1::INTEGER""#,
    ] {
        assert_eq!(rewrite_pg(source), source);
    }
}

#[test]
fn test_untyped_skips_statements_without_rows() {
    for source in [
        r#"q = "--sql\nDELETE FROM users""#,
        r#"q = "--sql\nINSERT INTO users (id) VALUES (1)""#,
        r#"q = "--sql\nCREATE TABLE users (id INTEGER)""#,
        r#"q = "--sql\nBEGIN""#,
        r#"q = "--sql\n""#,
        r#"q = "--sql SELECT x, y FROM pairs""#,
    ] {
        assert_eq!(rewrite_source(source, "postgres", None, None, true), source);
    }
}

#[test]
fn test_untyped_wraps_unparseable() {
    let source = r#"q = "--sql\nSELECT id FROM""#;
    let result = rewrite_source(source, "postgres", None, None, true);
    assert!(result.ends_with(r#"q = SQL[UNTYPED]("--sql\nSELECT id FROM")"#));
}

#[test]
fn test_multiline_triple_quoted_roundtrip() {
    let source = "q = \"\"\"--sql\nSELECT id::INTEGER\nFROM users\"\"\"\n";
    let result = rewrite_pg(source);
    assert_eq!(
        result,
        "from sqlty import SQL\nq = SQL[tuple[int]](\"\"\"--sql\nSELECT id::INTEGER\nFROM users\"\"\")\n"
    );
    assert_eq!(strip_source(&result, None), source);
}

fn wrapped(content: &str) -> bool {
    let source = format!("q = \"\"\"{content}\"\"\"\n");
    rewrite_source(&source, "postgres", None, None, false).contains("SQL[tuple[int]](")
}

#[test]
fn test_markers_infer() {
    for content in [
        r"--sql\nSELECT 1",
        r"--sql\r\nSELECT 1",
        r"-- sql\nSELECT 1",
        "--sql\nSELECT 1",
        "-- sql\r\nSELECT 1",
    ] {
        assert!(wrapped(content), "{content}");
    }
    for content in ["--sql SELECT 1", "-- sql SELECT 1", r"-- sqlx\nSELECT 1"] {
        assert!(!wrapped(content), "{content}");
    }
}

#[test]
fn test_ends_marker_line() {
    let options = Options::new("mysql", None, None, false).unwrap();
    let marked = |rest: &str| {
        let source = format!("q = \"\"\"--sql{rest}\"\"\"\n");
        sqlty_python::checker::check_source(&source, &options, &RuleConfig::default(), &[])
            .iter()
            .any(|d| d.rule == Rule::MysqlSqlMarker)
    };
    for rest in [
        "\nSELECT 1",
        r"\nSELECT 1",
        r"\r\nSELECT 1",
        "  \nSELECT 1",
        " -- users\nSELECT 1",
        " sqlty:db=analytics\nSELECT 1",
    ] {
        assert!(marked(rest), "{rest:?}");
    }
    for rest in [
        "SELECT 1",
        " query notes\nSELECT 1",
        "-- users\nSELECT 1",
        " SELECT 1",
    ] {
        assert!(!marked(rest), "{rest:?}");
    }
}

fn keep_lines(source: &str) -> String {
    let options = Options::new("postgres", None, None, false).unwrap();
    rewrite_source_with(source, &options, true)
}

#[test]
fn keep_lines_places_the_import_on_a_line_that_exists() {
    for (source, expected) in [
        ("\n\"\"\"Doc.\"\"\"  # c\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\n\"\"\"Doc.\"\"\"; from sqlty import SQL  # c\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("#!/usr/bin/env python\n# coding: sqlty\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "#!/usr/bin/env python\n# coding: sqlty\nfrom sqlty import SQL; q = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL; q = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\nfrom __future__ import (\n    annotations,\n)  # c\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom __future__ import (\n    annotations,\n); from sqlty import SQL  # c\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\ndef f():\n    pass\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL\ndef f():\n    pass\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\n\n@decorator\ndef f():\n    pass\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL\n@decorator\ndef f():\n    pass\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\n# c\nif x: y\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL  # c\nif x: y\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\n\"\"\"Doc.\"\"\"\nclass A: pass\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\n\"\"\"Doc.\"\"\"; from sqlty import SQL\nclass A: pass\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\n\"\"\"Doc.\"\"\"; x = 1\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\n\"\"\"Doc.\"\"\"; from sqlty import SQL; x = 1\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\nfrom sqlty import SQL\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("# coding: sqlty\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "# coding: sqlty\nfrom sqlty import SQL; q = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\"\"\"Multi\nline.\n\"\"\"\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\"\"\"Multi\nline.\n\"\"\"; from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\n\"\"\"Doc.\"\"\"\nfrom __future__ import annotations\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\n\"\"\"Doc.\"\"\"\nfrom __future__ import annotations; from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\n  # c\nclass A: pass\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL    # c\nclass A: pass\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\nmatch x:\n    case _: pass\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL\nmatch x:\n    case _: pass\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\nmatch = 1\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL; match = 1\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\nq = \\\n    \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL; q = \\\n    SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\n\"\"\"Doc.\"\"\"\r\nq = \"--sql\\nSELECT NOW()::TIMESTAMP AS t, 'a'::UUID AS u\"\r\n", "\n\"\"\"Doc.\"\"\"; import datetime; import uuid; from sqlty import SQL\r\nq = SQL[tuple[datetime.datetime, uuid.UUID]](\"--sql\\nSELECT NOW()::TIMESTAMP AS t, 'a'::UUID AS u\")\r\n"),
        ("\nfrom __future__ import annotations\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom __future__ import annotations; from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\nimport os\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n", "\nfrom sqlty import SQL; import os\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\n"),
        ("\r\n\"\"\"Doc.\"\"\"\r\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\r\n", "\r\n\"\"\"Doc.\"\"\"; from sqlty import SQL\r\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS x\")\r\n"),
    ] {
        assert_eq!(keep_lines(source), expected, "{source:?}");
    }
    let existing = "\nfrom sqlty import SQL\nq = \"--sql\\nSELECT 1::INTEGER AS x\"\n";
    assert_eq!(keep_lines(existing), rewrite_pg(existing));
}

#[test]
fn a_module_without_queries_is_unchanged() {
    assert_eq!(rewrite_source("x", "postgres", None, None, false), "x");
}

#[test]
fn a_backslash_before_a_crlf_joins_the_lines() {
    let source = "q = \"--sql\\nSELECT 1\\\r\n::INTEGER\"\n";
    let rewritten = rewrite_source(source, "postgres", None, None, false);
    assert!(rewritten.contains("SQL[tuple[int]]("), "{rewritten:?}");
    let source = "q = \"--sql\\nSELECT 1::INTEGER \" \\\r\n    \"AS n\"\r\n";
    assert_eq!(
        rewrite_pg(source),
        "from sqlty import SQL\r\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER \" \\\r\n    \"AS n\")\r\n"
    );
}

#[test]
fn an_unsupported_import_style_is_an_error() {
    assert_eq!(
        ImportStyle::parse(Some("import foo"))
            .err()
            .map(|e| e.to_string()),
        Some("Unsupported import-style: 'import foo'".to_string())
    );
}

#[test]
fn a_query_is_read_with_its_escapes_decoded() {
    let schema = "CREATE TABLE users (id INTEGER, name TEXT NOT NULL);";
    let (schema, _) = sqlty_sql::analyzer::load_schema_with_skipped(schema, "postgres");
    let typed = |content: &str| {
        let source = format!("q = \"\"\"--sql\\nSELECT {content} FROM users\"\"\"\n");
        let rewritten = rewrite_source(&source, "postgres", Some(&schema), None, false);
        rewritten.contains("SQL[tuple[str]](")
    };
    for content in [
        r"\x6eame",
        r"\u006eame",
        r"\U0000006eame",
        r"\156ame",
        r"\N{LATIN SMALL LETTER N}ame",
        "\\\r\nname",
        "\\\rname",
        r"\tname\v\f\r\n",
        r#"\"name\""#,
    ] {
        assert!(typed(content), "{content}");
    }
    for content in [
        r"\x6",
        r"\8ame",
        r"\N{NO SUCH NAME}ame",
        r"name\a",
        r"name\b",
    ] {
        assert!(!typed(content), "{content}");
    }
}

#[test]
fn a_file_may_end_inside_an_fstring_or_start_indented() {
    let q = "\"--sql\\nSELECT 1::INTEGER AS n\"";
    for tail in ["x = f\"{a", "x = f\"{a:x"] {
        assert_eq!(
            rewrite_pg(&format!("q = {q}\n{tail}")),
            format!("from sqlty import SQL\nq = SQL[tuple[int]]({q})\n{tail}")
        );
    }
    assert_eq!(
        rewrite_pg(&format!(" \"\"\"doc\"\"\"\nq = {q}\n")),
        format!("from sqlty import SQL\n \"\"\"doc\"\"\"\nq = SQL[tuple[int]]({q})\n")
    );
}

#[test]
fn a_wrapper_call_ends_at_its_own_closing_parenthesis() {
    let q = "\"--sql\\nSELECT 1::INTEGER AS n\"";
    let source = format!("a, b = SQL[T](f(\"(\", (1))), mod.SQL[tuple[int]]({q})\n");
    assert_eq!(rewrite_pg(&source), source);
    assert_eq!(strip_source(&source, None), source);
    let source = format!("a = SQL[A]({q})\nb = SQL[B](SQL[C]({q}))\n");
    assert_eq!(rewrite_pg(&source), source);
    assert_eq!(
        strip_source(&source, None),
        format!("a = {q}\nb = SQL[B]({q})\n")
    );
    for source in ["q = SQL[tuple[int]]()\n", "r = SQL[T](x)\n"] {
        assert_eq!(strip_source(source, None), source);
    }
    let source = format!("SQL[A({q})\n");
    assert_eq!(
        rewrite_pg(&source),
        format!("from sqlty import SQL\nSQL[A(SQL[tuple[int]]({q}))\n")
    );
}

#[test]
fn strip_keeps_the_parentheses_a_query_needs() {
    let (select, rest) = ("\"--sql\\nSELECT 1::INTEGER \"", "\"AS n\"");
    for (source, stripped) in [
        (
            format!("q = SQL[tuple[int]]({select}{rest},)\n"),
            format!("q = {select}{rest}\n"),
        ),
        (
            format!("q = SQL[tuple[int]]({select} {rest})\n"),
            format!("q = {select} {rest}\n"),
        ),
        (
            format!("q = SQL[tuple[int]]({select} \\\n {rest})\n"),
            format!("q = {select} \\\n {rest}\n"),
        ),
        (
            format!("q = SQL[tuple[int]]({select}\n {rest})\n"),
            format!("q = ({select}\n {rest})\n"),
        ),
        (
            format!("q = (SQL[tuple[int]]({select}\n {rest}))\n"),
            format!("q = ({select}\n {rest})\n"),
        ),
        (
            format!("q = (SQL[tuple[int]](  # c\n{select}{rest}))\n"),
            format!("q = ((  # c\n{select}{rest}))\n"),
        ),
        (
            format!("q = SQL[tuple[int]]({select}{rest},  # c\n)\n"),
            format!("q = ({select}{rest}  # c\n)\n"),
        ),
        (
            format!("if\"(\": pass\nq = SQL[tuple[int]](\n {select}\n {rest}\n)\n"),
            format!("if\"(\": pass\nq = (\n {select}\n {rest}\n)\n"),
        ),
        (
            format!("q = SQL[tuple[int]]({select}  # c\n  'AS n'  # e\n)\n"),
            format!("q = ({select}  # c\n  'AS n'  # e\n)\n"),
        ),
    ] {
        assert_eq!(strip_source(&source, None), stripped, "{source}");
    }
}

#[test]
fn strings_join_into_one_query_until_their_logical_line_ends() {
    let q = "\"--sql\\nSELECT 1::INTEGER AS n\"";
    let wrapped = "SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER AS n\")";
    let source = format!(
        "a = ({q}  # c\n \"\")\nb = {q}\n\"w\"\nx = f\"{{\"(\"}}\"\nq = {q}\n\"\"\"doc\"\"\"\n"
    );
    assert_eq!(
        rewrite_pg(&source),
        format!("from sqlty import SQL\na = (SQL[tuple[int]]({q}  # c\n \"\"))\nb = {wrapped}\n\"w\"\nx = f\"{{\"(\"}}\"\nq = {wrapped}\n\"\"\"doc\"\"\"\n")
    );
    let (select, rest) = ("\"--sql\\nSELECT 1::INTEGER \"", "\"AS n\"");
    for (before, after) in [
        ("x = (\ndef f(): pass\nq = (", ")\n"),
        ("x = (a\n@ b, ", ")\n"),
        ("x = {", "}\n"),
        ("f(g(), ", ")\n"),
    ] {
        assert_eq!(
            rewrite_pg(&format!("{before}{select}\n{rest}{after}")),
            format!("from sqlty import SQL\n{before}SQL[tuple[int]]({select}\n{rest}){after}"),
        );
    }
    let source = format!("x = ({q}\n{q}\n");
    assert_eq!(
        rewrite_pg(&source),
        format!("from sqlty import SQL\nx = ({wrapped}\n{wrapped}\n")
    );
}

#[test]
fn imports_already_there_are_kept_and_a_removed_import_takes_its_blank_line() {
    assert_eq!(
        rewrite_pg("from sqlty import SQL\nq = \"--sql\\nSELECT 1::INTEGER\"\n"),
        "from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER\")\n"
    );
    assert_eq!(
        strip_source(
            "import os\n\nfrom sqlty import SQL\n\nq = SQL[tuple[int]](\"--sql\\nSELECT 1\")\n",
            None
        ),
        "import os\n\nq = \"--sql\\nSELECT 1\"\n"
    );
    assert_eq!(
        strip_source("from datetime import date as d\nfrom datetime import time as datetime_time\nfrom sqlty import SQL\nq = SQL[tuple[d]](\"--sql\\nSELECT 1\")\n", None),
        "from datetime import date as d\nq = \"--sql\\nSELECT 1\"\n"
    );
}

#[test]
fn a_string_open_at_the_end_of_the_file_is_left_alone() {
    for source in [r#"q = "--sql\nSELECT 1 \"#, "q = '''--sql\nSELECT 1\n"] {
        assert_eq!(rewrite_pg(source), source);
    }
}
