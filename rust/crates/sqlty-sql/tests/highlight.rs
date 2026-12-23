//! `highlight`: what names resolve to against a schema, which words are functions, and what
//! stays uncolored.

use sqlty_sql::analyzer::load_schema_with_skipped;
use sqlty_sql::highlight::{highlight, Highlight};

fn names<'a>(sql: &'a str, schema: &str, dialect: &str) -> Vec<(&'a str, Highlight)> {
    let (schema, _) = load_schema_with_skipped(schema, dialect);
    highlight(sql, dialect, Some(&schema))
        .into_iter()
        .filter(|(_, kind)| {
            !matches!(
                kind,
                Highlight::Keyword | Highlight::Operator | Highlight::Number | Highlight::String
            )
        })
        .map(|(range, kind)| (&sql[range], kind))
        .collect()
}

#[test]
fn quoted_names_keep_their_quotes() {
    let schema = r#"CREATE TABLE "Users" ("Id" INT); CREATE TABLE app.t (x INT);"#;
    assert_eq!(
        names(
            r#"SELECT "U"."Id", app.t.x FROM "Users" AS "U", app.t"#,
            schema,
            "postgres"
        ),
        [
            (r#""U""#, Highlight::Variable { declaration: false }),
            (r#""Id""#, Highlight::Column { deprecated: false }),
            ("app", Highlight::Schema),
            ("t", Highlight::Table),
            ("x", Highlight::Column { deprecated: false }),
            (r#""Users""#, Highlight::Table),
            (r#""U""#, Highlight::Variable { declaration: true }),
            ("app", Highlight::Schema),
            ("t", Highlight::Table),
        ]
    );
}

#[test]
fn a_table_read_by_its_name_is_the_table() {
    let schema = "CREATE TABLE Users (id INT)";
    assert_eq!(
        names("SELECT USERS.id FROM Users", schema, "postgres"),
        [
            ("USERS", Highlight::Table),
            ("id", Highlight::Column { deprecated: false }),
            ("Users", Highlight::Table),
        ]
    );
}

#[test]
fn cast_types() {
    let schema = "CREATE DOMAIN email AS TEXT; CREATE TABLE t (x TEXT)";
    let types: Vec<_> = names(
        "SELECT x::email, CAST(x AS int), x::pg_catalog.int4, x::varchar(3), \
         coalesce(x, 'a') AS int FROM t",
        schema,
        "postgres",
    )
    .into_iter()
    .filter(|(_, kind)| matches!(kind, Highlight::Type { .. }))
    .collect();
    assert_eq!(
        types,
        [
            ("email", Highlight::Type { builtin: false }),
            ("int", Highlight::Type { builtin: true }),
            ("int4", Highlight::Type { builtin: true }),
            ("varchar", Highlight::Type { builtin: true }),
        ]
    );
}

#[test]
fn names_the_schema_does_not_define_stay_uncolored() {
    let schema = "CREATE TABLE users (id INT)";
    assert_eq!(
        names("SELECT id FROM users", schema, "postgres"),
        [
            ("id", Highlight::Column { deprecated: false }),
            ("users", Highlight::Table),
        ]
    );
    assert_eq!(names("SELECT id FROM users", "", "postgres"), []);
}

#[test]
fn many_names_in_one_long_line() {
    let schema = "CREATE TABLE t (id INT)";
    let sql = format!("SELECT {} FROM t", vec!["t.id"; 2_000].join(", "));
    assert_eq!(names(&sql, schema, "postgres").len(), 2 * 2_000 + 1);
}

fn functions<'a>(sql: &'a str, dialect: &str) -> Vec<&'a str> {
    highlight(sql, dialect, None)
        .into_iter()
        .filter(|(_, kind)| matches!(kind, Highlight::Function { .. }))
        .map(|(range, _)| &sql[range])
        .collect()
}

#[test]
fn a_word_called_is_a_function() {
    for dialect in ["postgres", "mysql", "sqlite", "duckdb"] {
        assert_eq!(
            functions(
                "SELECT count(*), coalesce(name, ''), count FROM t WHERE created < now()",
                dialect
            ),
            ["count", "coalesce", "now"],
            "{dialect}"
        );
    }
    assert_eq!(
        functions(
            "SELECT pg_catalog.now(), \"my fn\"(1) FROM t WHERE id IN (1) AND EXISTS (SELECT 1)",
            "postgres"
        ),
        ["now", "\"my fn\""]
    );
    assert_eq!(
        functions(
            "WITH c(a) AS (SELECT 1) INSERT INTO public.t(a) SELECT CAST(a AS numeric(10, 2)), \
             a::varchar(3), count (a) FROM c AS x(a) JOIN u USING (a) VALUES (1)",
            "postgres"
        ),
        Vec::<&str>::new()
    );
    for sql in [
        "WITH a AS (SELECT 1), b(x) AS (SELECT 2) SELECT x FROM b",
        "SELECT n FROM generate_series(1, 3) g(n)",
        "SELECT id FROM unnest(%(ids)s::int[]) t(id)",
        "CREATE TABLE IF NOT EXISTS t(a varchar(3), b numeric(10, 2))",
        "COPY users(id) FROM STDIN",
        "INSERT INTO /* c */ users(id) VALUES (1)",
    ] {
        assert!(
            functions(sql, "postgres")
                .iter()
                .all(|name| ["generate_series", "unnest"].contains(name)),
            "{sql}"
        );
    }
    assert_eq!(
        functions("SELECT count(*) AS n, lower(x) FROM t", "postgres"),
        ["count", "lower"]
    );
}

#[test]
fn every_kind_has_its_token_type_and_modifiers() {
    let kinds = [
        (Highlight::Keyword, "keyword", &[][..]),
        (
            Highlight::Function { builtin: true },
            "function",
            &["defaultLibrary"],
        ),
        (Highlight::String, "string", &[]),
        (Highlight::Number, "number", &[]),
        (Highlight::Comment, "comment", &[]),
        (Highlight::Operator, "operator", &[]),
        (Highlight::Parameter, "parameter", &[]),
        (Highlight::Table, "class", &[]),
        (Highlight::View, "interface", &[]),
        (Highlight::Schema, "namespace", &[]),
        (Highlight::EnumMember, "enumMember", &[]),
        (
            Highlight::Variable { declaration: true },
            "variable",
            &["declaration"],
        ),
        (
            Highlight::Column { deprecated: true },
            "property",
            &["deprecated"],
        ),
        (
            Highlight::Type { builtin: true },
            "type",
            &["defaultLibrary"],
        ),
        (Highlight::Type { builtin: false }, "type", &[]),
    ];
    for (kind, token_type, modifiers) in kinds {
        assert_eq!(
            (kind.token_type(), kind.modifiers()),
            (token_type, modifiers)
        );
    }
}

#[test]
fn a_view_and_the_columns_a_statement_writes() {
    let schema = "CREATE TABLE t (a INT, b INT, c INT); CREATE VIEW v AS SELECT a FROM t;";
    assert_eq!(
        names("SELECT v.a FROM v", schema, "postgres"),
        [
            ("v", Highlight::View),
            ("a", Highlight::Column { deprecated: false }),
            ("v", Highlight::View),
        ]
    );
    let column = Highlight::Column { deprecated: false };
    assert_eq!(
        names("UPDATE t SET a = 1, (b, x) = (2, 3)", schema, "postgres"),
        [("t", Highlight::Table), ("a", column), ("b", column)]
    );
    assert_eq!(
        names("INSERT INTO t (c, x) VALUES (1, 2)", schema, "postgres"),
        [("t", Highlight::Table), ("c", column)]
    );
}

#[test]
fn a_pivot_names_only_its_table() {
    let schema = "CREATE TABLE t (x INT, y TEXT)";
    assert_eq!(
        names(
            "SELECT * FROM t PIVOT (sum(x) FOR y IN ('a'))",
            schema,
            "duckdb"
        )
        .into_iter()
        .filter(|(_, kind)| !matches!(kind, Highlight::Function { .. }))
        .collect::<Vec<_>>(),
        [("t", Highlight::Table)]
    );
}

#[test]
fn a_call_on_a_literal() {
    let found = names(
        "SELECT 'a'.lower(1) FROM t",
        "CREATE TABLE t (a INT)",
        "postgres",
    );
    assert!(found.contains(&("lower", Highlight::Function { builtin: true })));
}

#[test]
fn a_stray_parenthesis_ends_no_call() {
    assert_eq!(
        functions("SELECT a) FROM t WHERE lower(b)", "postgres"),
        ["lower"]
    );
}

#[test]
fn every_statement_names_its_tables() {
    let schema = "CREATE TABLE a (x INT); CREATE TABLE b (y INT)";
    assert_eq!(
        names(
            "SELECT x FROM a; DELETE FROM b WHERE y = 1",
            schema,
            "postgres"
        ),
        [
            ("x", Highlight::Column { deprecated: false }),
            ("a", Highlight::Table),
            ("b", Highlight::Table),
            ("y", Highlight::Column { deprecated: false }),
        ]
    );
}

#[test]
fn a_type_of_many_words_colors_each() {
    let types: Vec<_> = names(
        "SELECT x::double precision, CAST(x AS timestamp(3) with time zone), \
         x::character varying(9), x::interval day to second, x::time without time zone, \
         x::bit varying FROM t",
        "CREATE TABLE t (x TEXT)",
        "postgres",
    )
    .into_iter()
    .filter(|(_, kind)| matches!(kind, Highlight::Type { .. }))
    .map(|(text, _)| text)
    .collect();
    assert_eq!(
        types.join(" "),
        "double precision timestamp with time zone character varying interval day to second \
         time without time zone bit varying"
    );
}

#[test]
fn a_mysql_cast_to_an_unsigned_integer() {
    let types: Vec<_> = names(
        "SELECT CAST(x AS UNSIGNED INTEGER), CAST(x AS SIGNED) FROM t",
        "CREATE TABLE t (x TEXT)",
        "mysql",
    )
    .into_iter()
    .filter(|(_, kind)| matches!(kind, Highlight::Type { .. }))
    .map(|(text, _)| text)
    .collect();
    assert_eq!(types, ["UNSIGNED", "INTEGER", "SIGNED"]);
}

#[test]
fn labels_of_an_enum_are_its_members() {
    let schema = "CREATE TYPE mood AS ENUM ('ok', 'sad'); \
                  CREATE TABLE t (m mood, n TEXT CHECK (n IN ('a', 'b')), s TEXT)";
    let members = |sql| -> Vec<&str> {
        names(sql, schema, "postgres")
            .into_iter()
            .filter(|(_, kind)| *kind == Highlight::EnumMember)
            .map(|(text, _)| text)
            .collect()
    };
    assert_eq!(
        members("SELECT m FROM t WHERE m = 'ok' OR 'sad' <> m OR n IN ('a', 'z') OR s = 'ok'"),
        ["'ok'", "'sad'", "'a'"]
    );
    assert_eq!(
        members("SELECT m = 'sad' AS b FROM t JOIN t AS u ON u.m = 'ok'"),
        ["'sad'", "'ok'"]
    );
    assert_eq!(
        members("INSERT INTO t (m, s) VALUES ('ok', 'ok'), ('meh', 'sad')"),
        ["'ok'"]
    );
    assert_eq!(
        members("UPDATE t SET m = 'sad' WHERE m = 'ok'"),
        ["'sad'", "'ok'"]
    );
}

#[test]
fn a_duckdb_enum_written_or_compared() {
    let members: Vec<_> = names(
        "INSERT INTO t (m) VALUES ('ok'); UPDATE t SET m = 'sad' WHERE m = 'ok'",
        "CREATE TYPE mood AS ENUM ('ok', 'sad'); CREATE TABLE t (m mood)",
        "duckdb",
    )
    .into_iter()
    .filter(|(_, kind)| *kind == Highlight::EnumMember)
    .map(|(text, _)| text)
    .collect();
    assert_eq!(members, ["'ok'", "'sad'", "'ok'"]);
}

#[test]
fn a_keyword_after_a_cast_being_typed_stays_a_keyword() {
    for sql in ["SELECT x:: FROM t", "SELECT CAST(x AS FROM t"] {
        let found = highlight(sql, "postgres", None);
        let from = found
            .iter()
            .find(|(range, _)| &sql[range.clone()] == "FROM");
        assert_eq!(
            from.map(|(_, kind)| *kind),
            Some(Highlight::Keyword),
            "{sql}"
        );
    }
}

fn colored<'a>(sql: &'a str, dialect: &str) -> Vec<(&'a str, Highlight)> {
    highlight(sql, dialect, None)
        .into_iter()
        .map(|(range, kind)| (&sql[range], kind))
        .collect()
}

#[test]
fn a_long_line_with_many_placeholders() {
    let sql = format!(
        "SELECT x\nFROM t WHERE a IN ({})",
        vec!["%s"; 50_000].join(", ")
    );
    let found = colored(&sql, "postgres");
    assert_eq!(found.len(), 4 + 50_000);
    assert_eq!(
        found[3..6],
        [
            ("IN", Highlight::Keyword),
            ("%s", Highlight::Parameter),
            ("%s", Highlight::Parameter)
        ]
    );
}

#[test]
fn names_that_sqlparser_knows_as_keywords_stay_names() {
    let sql = "SELECT name, status, \"select\", t.order FROM t WHERE type IS NOT NULL";
    let keywords: Vec<_> = colored(sql, "postgres")
        .into_iter()
        .filter(|(_, kind)| *kind == Highlight::Keyword)
        .map(|(text, _)| text)
        .collect();
    assert_eq!(keywords, ["SELECT", "FROM", "WHERE", "IS", "NOT", "NULL"]);
}

#[test]
fn literals_comments_and_operators() {
    assert_eq!(
        colored(
            "SELECT 'a''b', 1.5, data->>'k', x::int /* c\n d */ FROM t;",
            "postgres"
        ),
        [
            ("SELECT", Highlight::Keyword),
            ("'a''b'", Highlight::String),
            ("1.5", Highlight::Number),
            ("->>", Highlight::Operator),
            ("'k'", Highlight::String),
            ("::", Highlight::Operator),
            ("int", Highlight::Type { builtin: false }),
            ("/* c\n d */", Highlight::Comment),
            ("FROM", Highlight::Keyword),
        ]
    );
    assert_eq!(
        colored("SELECT %(id)s % 2, '%s' FROM t", "postgres"),
        [
            ("SELECT", Highlight::Keyword),
            ("%(id)s", Highlight::Parameter),
            ("%", Highlight::Operator),
            ("2", Highlight::Number),
            ("'%s'", Highlight::String),
            ("FROM", Highlight::Keyword),
        ]
    );
    assert_eq!(
        colored("SELECT ? -- é\n", "sqlite"),
        [
            ("SELECT", Highlight::Keyword),
            ("?", Highlight::Parameter),
            ("-- é", Highlight::Comment),
        ]
    );
}

#[test]
fn an_unterminated_token_ends_the_colors() {
    for unterminated in ["$$b", "$x$b", "'b", "\"b", "/* b"] {
        let sql = format!("SELECT 1 -- a\n{unterminated}");
        assert_eq!(
            colored(&sql, "postgres"),
            [
                ("SELECT", Highlight::Keyword),
                ("1", Highlight::Number),
                ("-- a", Highlight::Comment),
            ],
            "{unterminated}"
        );
    }
    assert_eq!(
        colored("SELECT 1 FROM t WHERE x = 'ab", "postgres"),
        [
            ("SELECT", Highlight::Keyword),
            ("1", Highlight::Number),
            ("FROM", Highlight::Keyword),
            ("WHERE", Highlight::Keyword),
            ("=", Highlight::Operator),
        ]
    );
}

#[test]
fn functions_and_types_the_schema_defines_are_not_built_in() {
    let found = names(
        "SELECT f(), g(), h(), 1::mood, 1::pt, 1::pct, 1::nope",
        "CREATE TABLE t (id int); CREATE TYPE mood AS ENUM ('a');
        CREATE TYPE pt AS (x int); CREATE DOMAIN pct AS int;
        CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1';
        CREATE FUNCTION g() LANGUAGE sql AS 'SELECT 1';",
        "postgres",
    );
    assert_eq!(
        found,
        [
            ("f", Highlight::Function { builtin: false }),
            ("g", Highlight::Function { builtin: false }),
            ("h", Highlight::Function { builtin: true }),
            ("mood", Highlight::Type { builtin: false }),
            ("pt", Highlight::Type { builtin: false }),
            ("pct", Highlight::Type { builtin: false }),
            ("nope", Highlight::Type { builtin: true }),
        ]
    );
}

#[test]
#[expect(clippy::disallowed_methods, reason = "test reads the grammars")]
fn the_vs_code_grammars_color_the_keywords_highlight_does() {
    let keyword =
        |word: &str| highlight(word, "postgres", None) == [(0..word.len(), Highlight::Keyword)];
    for name in ["sql-injection", "sql-injection-multi"] {
        let path = format!(
            "{}/../../../editors/vscode/syntaxes/{name}.tmLanguage.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let grammar = std::fs::read_to_string(&path).expect(&path);
        let (_, rest) = grammar.split_once("(?:ALL|").expect(&path);
        let (words, _) = rest.split_once(')').expect(&path);
        let colored: Vec<&str> = std::iter::once("ALL").chain(words.split('|')).collect();
        let missed: Vec<&str> = colored
            .iter()
            .copied()
            .filter(|word| !keyword(word))
            .collect();
        assert!(missed.is_empty(), "{path} colors {missed:?}");
        let uncolored: Vec<&str> = sqlparser::keywords::ALL_KEYWORDS
            .iter()
            .copied()
            .filter(|word| keyword(word) && !colored.contains(word))
            .collect();
        assert!(uncolored.is_empty(), "{path} does not color {uncolored:?}");
    }
}
