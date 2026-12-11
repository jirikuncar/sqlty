//! Loading and validating the sqlty table: messages, defaults and the table of each file.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use sqlty_config::*;
use sqlty_sql::Dialect;
use toml::{Table, Value};

fn invalid(toml: &str) -> String {
    validate(toml.parse().unwrap(), "sqlty.toml").unwrap_err().0
}

#[test]
fn a_rule_table_gives_its_severity_and_options() {
    let config = validate(
        "[rules]\nselect-star = 'error'\nmissing-lock-timeout = { max = '2s' }\n\
         [rules.unknown-column]\nseverity = 'warn'"
            .parse()
            .unwrap(),
        "sqlty.toml",
    )
    .unwrap();
    assert_eq!(
        rule_entries(config.table.get("rules")),
        [
            ("select-star".to_string(), "error".to_string()),
            ("missing-lock-timeout.max".to_string(), "2s".to_string()),
            ("unknown-column".to_string(), "warn".to_string()),
        ]
    );
}

#[test]
fn deprecated_columns_are_carried_with_the_types() {
    let table = "[deprecated-columns]\n'users.a' = { use = 'b', remove-after = 'soon' }\n\
                 'users.c' = {}";
    let table = validate(table.parse().unwrap(), "sqlty.toml")
        .unwrap()
        .table;
    assert_eq!(
        deprecated_types(&table),
        [
            ("!users.a".to_string(), "b\tsoon".to_string()),
            ("!users.c".to_string(), "\t".to_string()),
        ]
    );
}

#[test]
fn tables_hinted_under_ten_thousand_rows_are_small() {
    let table: Table =
        "users = 9_999\n'public.Teams' = 0\n'\"Big\"' = 10_000\n'app.x' = 1\n'x;' = 1"
            .parse()
            .unwrap();
    let mut small = small_tables(&Table::from_iter([(
        "table-rows".to_string(),
        Value::Table(table),
    )]));
    small.sort();
    assert_eq!(small, ["app.x", "teams", "users"]);
}

#[test]
fn tenancy_is_carried_with_the_types() {
    let table = "[tenancy]\ntable = 'public.orgs'\nexclude = ['a.b', 'c.d']";
    let table = validate(table.parse().unwrap(), "sqlty.toml")
        .unwrap()
        .table;
    assert_eq!(
        deprecated_types(&table),
        [(
            "&tenancy".to_string(),
            "public.orgs\ta.b,c.d\t\t".to_string()
        )]
    );
}

#[test]
fn rules_merge_rule_by_rule() {
    let merged = |under: &str, over: &str| {
        let mut under: Table = under.parse().unwrap();
        merge_rules(&mut under, over.parse().unwrap());
        rule_entries(Some(&Value::Table(under)))
    };
    let entries = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        let pair = |(key, value): &(&str, &str)| (key.to_string(), value.to_string());
        pairs.iter().map(pair).collect()
    };
    let max = "missing-lock-timeout = { max = '1s' }";
    let error = "missing-lock-timeout = 'error'";
    let both = [
        ("missing-lock-timeout.max", "1s"),
        ("missing-lock-timeout", "error"),
    ];
    assert_eq!(merged(max, error), entries(&both));
    assert_eq!(
        merged(error, max),
        entries(&[
            ("missing-lock-timeout", "error"),
            ("missing-lock-timeout.max", "1s")
        ])
    );
    assert_eq!(
        merged(error, "missing-lock-timeout = 'warn'"),
        entries(&[("missing-lock-timeout", "warn")])
    );
    assert_eq!(
        merged("", max),
        entries(&[("missing-lock-timeout.max", "1s")])
    );
}

#[test]
fn suggests_like_difflib() {
    assert_eq!(suggest("dialet", &TOOL_KEYS), " (did you mean 'dialect'?)");
    assert_eq!(
        suggest("import_style", &TOOL_KEYS),
        " (did you mean 'import-style'?)"
    );
    assert_eq!(
        suggest("postgress", &Dialect::NAMES),
        " (did you mean 'postgres'?)"
    );
    assert_eq!(
        suggest("duck", &Dialect::NAMES),
        " (did you mean 'duckdb'?)"
    );
    assert_eq!(suggest("bogus", &TOOL_KEYS), "");
    assert_eq!(suggest("abcd", &["bcde"]), " (did you mean 'bcde'?)");
    assert_eq!(suggest("abcde", &["abcxy"]), " (did you mean 'abcxy'?)");
    assert_eq!(
        suggest("abcd", &["abce", "bcde"]),
        " (did you mean 'bcde'?)"
    );
    assert_eq!(suggest("abcd", &["bxyz"]), "");
    assert_eq!(suggest("", &[""]), " (did you mean ''?)");
}

#[test]
fn reports_unknown_keys_rules_and_severities() {
    assert_eq!(
        invalid("type-modules = []"),
        "sqlty.toml: unknown key 'type-modules' in [tool.sqlty]: removed, since `check` \
             reads row types from source and never imports a module"
    );
    for (toml, message, valid) in [
        (
            "[rules]\nstale-typ = 'warn'",
            "did you mean 'stale-type'?",
            "[rules]\nstale-type = 'warn'",
        ),
        (
            "[rules]\nstale-type = 'loud'",
            "invalid severity 'loud'",
            "[rules]\nstale-type = 'error'",
        ),
        (
            "[rules]\nstale-type = 1",
            "invalid severity 1",
            "[rules]\nstale-type = 'ignore'",
        ),
        (
            "[rules.missing-lock-timeout]\nmax = 2",
            "invalid max 2",
            "[rules.missing-lock-timeout]\nmax = '2s'",
        ),
        (
            "deprecated-columns = 1",
            "deprecated-columns] must be a table",
            "[deprecated-columns]\n'u.e' = {}",
        ),
        (
            "[deprecated-columns]\nemail = {}",
            "'email' must be table.column",
            "[deprecated-columns]\n'u.email' = {}",
        ),
        (
            "[deprecated-columns]\n'u.e' = 'x'",
            "'u.e' must be a table of use",
            "[deprecated-columns]\n'u.e' = {}",
        ),
        (
            "[deprecated-columns]\n'u.e' = { uses = 'f' }",
            "did you mean 'use'?",
            "[deprecated-columns]\n'u.e' = { use = 'f' }",
        ),
        (
            "[deprecated-columns]\n'u.e' = { use = 1 }",
            "'u.e' use must be a string",
            "[deprecated-columns]\n'u.e' = { use = 'f' }",
        ),
        (
            "table-rows = 250",
            "table-rows] must be a table of table = row count",
            "[table-rows]\nusers = 250",
        ),
        (
            "[table-rows]\n'users;' = 250",
            "'users;' must be a table name",
            "[table-rows]\nusers = 250",
        ),
        (
            "[table-rows]\n'\"\"' = 1",
            "'\"\"' must be a table name",
            "[table-rows]\nusers = 1",
        ),
        (
            "[table-rows]\n'users -- c' = 1",
            "'users -- c' must be a table name",
            "[table-rows]\nusers = 1",
        ),
        (
            "[table-rows]\n'users /* c */' = 1",
            "'users /* c */' must be a table name",
            "[table-rows]\nusers = 1",
        ),
        (
            "[table-rows]\n'a.b.c.d' = 1",
            "'a.b.c.d' must be a table name",
            "[table-rows]\nusers = 1",
        ),
        (
            "[table-rows]\n'a..b' = 1",
            "'a..b' must be a table name",
            "[table-rows]\nusers = 1",
        ),
        (
            "[table-rows]\n'.a' = 1",
            "'.a' must be a table name",
            "[table-rows]\nusers = 1",
        ),
        (
            "[table-rows]\nusers = -1",
            "'users' must be a row count, a non-negative integer",
            "[table-rows]\nusers = 0",
        ),
        (
            "[table-rows]\nusers = 2.5",
            "'users' must be a row count",
            "[table-rows]\nusers = 2",
        ),
        (
            "[table-rows]\nusers = '250'",
            "'users' must be a row count",
            "[table-rows]\nusers = 250",
        ),
        (
            "[table-rows]\nusers = { rows = 250 }",
            "'users' must be a row count",
            "[table-rows]\nusers = 250",
        ),
        (
            "[table-rows]\nusers = 1\n'public.USERS' = 2",
            "'users' and 'public.USERS' name the same table",
            "[table-rows]\nusers = 1\n'app.users' = 2",
        ),
        (
            "[databases.x.table-rows]\nusers = 1",
            "unknown key 'table-rows'",
            "[table-rows]\nusers = 1",
        ),
        (
            "tenancy = 'orgs'",
            "tenancy] must be a table",
            "[tenancy]\ntable = 'orgs'",
        ),
        (
            "[tenancy]\ntabel = 'orgs'",
            "did you mean 'table'?",
            "[tenancy]\ntable = 'orgs'",
        ),
        (
            "[tenancy]\ntable = ''",
            "table must name the tenant table",
            "[tenancy]\ntable = 'orgs'",
        ),
        (
            "[tenancy]\nsession-functions = ['']",
            "session-functions must be a list of function names",
            "[tenancy]\ntable = 'orgs'\nsession-functions = ['f']",
        ),
        (
            "[tenancy]\ntable = 'a,b'",
            "table must name the tenant table",
            "[tenancy]\ntable = 'a'",
        ),
        (
            "[tenancy]\ntable = 'orgs'\ncolumns = ['org']",
            "columns must be a list of table.column",
            "[tenancy]\ntable = 'orgs'\ncolumns = ['u.org']",
        ),
        (
            "[tenancy]\ntable = 'orgs'\nexclude = 'a.b'",
            "exclude must be a list of table.column",
            "[tenancy]\ntable = 'orgs'\nexclude = ['a.b']",
        ),
        (
            "[rules.missing-lock-timeout]\nseverity = 1",
            "invalid severity 1",
            "[rules.missing-lock-timeout]\nseverity = 'warn'",
        ),
        (
            "[[overrides]]\nrule = {}",
            "did you mean 'rules'?",
            "[[overrides]]\nrules = {}",
        ),
        (
            "[[functions]]\nquery = 'q'",
            "unknown key 'query'",
            "[[functions]]\nimport-path = 'db.ok'\nquery-param = 'q'",
        ),
        (
            "dialect = 'postgress'",
            "did you mean 'postgres'?",
            "dialect = 'postgres'",
        ),
        (
            "dialect = 1",
            "dialect must be a string",
            "dialect = 'postgres'",
        ),
        (
            "extend = []",
            "extend must be a string",
            "extend = 'base.toml'",
        ),
        (
            "schema = 1",
            "schema must be a path",
            "schema = 'schema.sql'",
        ),
        (
            "max-query-variants = 0",
            "positive integer",
            "max-query-variants = 4",
        ),
        (
            "coerce-row-types = \"app.User\"",
            "list of row type names",
            "coerce-row-types = [\"app.User\"]",
        ),
        (
            "driver = \"psycopg2\"",
            "must be \"psycopg\" or \"asyncpg\"",
            "driver = \"psycopg\"",
        ),
        (
            "row-style = \"nope\"",
            "row-style must be one of: tuple, namedtuple, typeddict, dataclass, pydantic",
            "row-style = \"tuple\"",
        ),
        (
            "row-style = 1",
            "row-style must be one of: tuple, namedtuple, typeddict, dataclass, pydantic",
            "row-style = \"dataclass\"",
        ),
    ] {
        assert!(invalid(toml).contains(message), "{toml}");
        assert!(
            validate(valid.parse().unwrap(), "sqlty.toml").is_ok(),
            "{valid}"
        );
    }
    assert_eq!(
        invalid("[rules.select-star]\nmax = '2s'"),
        "sqlty.toml: unknown key 'max' in [tool.sqlty.rules.select-star]; expected one of: severity"
    );
    for version in ["python-version = \"3.11\"", "python-version = 3.12"] {
        assert!(invalid(version).contains("python-version must be one of: 3.12, 3.13, 3.14, 3.15"));
    }
    assert!(validate("python-version = \"3.12\"".parse().unwrap(), "sqlty.toml").is_ok());
    for version in [
        "version = \"16\"",
        "version = \">=x\"",
        "version = \"~=16\"",
    ] {
        assert!(invalid(version).contains("version must be a specifier such as \">=16\""));
    }
    assert!(invalid("version = 16").contains("version must be a string"));
    assert!(invalid("[databases.local]\nversion = '3.35'")
        .contains("[tool.sqlty.databases.local] version must be a specifier"));
    assert!(validate("version = \">= 14.2, <18\"".parse().unwrap(), "sqlty.toml").is_ok());
    assert!(invalid("types = { DATE = 1 }").contains("types must be a table"));
    assert!(invalid("databases = 1").contains("databases must be a table of tables"));
    assert!(validate(
        "types = { DATE = \"list[\" }".parse().unwrap(),
        "sqlty.toml"
    )
    .is_ok());
    assert!(invalid("[databases.default]").contains("not 'default'"));
    assert!(invalid("[databases.'a b']").contains("letters, digits"));
    assert_eq!(
        invalid("[databases.analytics]\nimport-style = 'import sqlty'"),
        "sqlty.toml: unknown key 'import-style' in [tool.sqlty.databases.analytics]; \
         expected one of: dialect, version, schema, queries, query-format, rules, types, \
         deprecated-columns, functions, include, exclude"
    );
    assert!(invalid("[databases.a]\ninclude = 'x'").contains("include must be a list"));
    assert!(invalid("[databases.a]\ndialect = 'duck'").starts_with(
        "sqlty.toml: [tool.sqlty.databases.a] unknown dialect 'duck' (did you mean 'duckdb'?)"
    ));
}

#[test]
fn fills_the_globs_of_each_database() {
    let config = validate(
        "[databases.analytics]\ndialect = 'duckdb'\nfunctions = [{ import-path = 'r' }]"
            .parse()
            .unwrap(),
        "sqlty.toml",
    )
    .unwrap();
    let expected: Table = "[databases.analytics]\ndialect = 'duckdb'\ninclude = []\nexclude = []"
        .parse()
        .unwrap();
    assert_eq!(config.table, expected);
    assert_eq!(config.skipped_functions, ["{ import-path = \"r\" }"]);
}

#[test]
fn fills_overrides_and_skips_incomplete_functions() {
    let config = validate(
        "functions = ['junk', { import-path = 'db.run' }, { import-path = 'db.ok', query-param = 'q' }]\n\
             [[overrides]]\ninclude = ['a']"
            .parse()
            .unwrap(),
        "sqlty.toml",
    )
    .unwrap();
    let expected: Table = "functions = [{ import-path = 'db.ok', query-param = 'q' }]\n\
             [[overrides]]\ninclude = ['a']\nexclude = []\nrules = {}"
        .parse()
        .unwrap();
    assert_eq!(config.table, expected);
    assert_eq!(
        config.skipped_functions,
        ["\"junk\"", "{ import-path = \"db.run\" }"]
    );
}

#[test]
fn loads_the_table_of_each_file() {
    let load = |data: &str, name| load(data.as_bytes(), name, name, false);
    let dialect = |config: Option<Config>| {
        config.unwrap().table["dialect"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        dialect(load("[tool.sqlty]\ndialect = 'mysql'", "pyproject.toml").unwrap()),
        "mysql"
    );
    assert_eq!(
        dialect(
            load(
                "[workspace.metadata.sqlty]\ndialect = 'sqlite'",
                "Cargo.toml"
            )
            .unwrap()
        ),
        "sqlite"
    );
    assert_eq!(load("[project]\nname = 'x'", "pyproject.toml"), Ok(None));
    assert_eq!(load("[package]\nmetadata = 1", "Cargo.toml"), Ok(None));
    assert!(matches!(
        load("[tool.sqlty", "pyproject.toml"),
        Err(LoadError::Syntax(_))
    ));
    assert!(matches!(
        sqlty_config::load(b"\xff", "sqlty.toml", "x", true),
        Err(LoadError::Syntax(_))
    ));
    assert_eq!(
        sqlty_config::load(b"", "Cargo.toml", "Cargo.toml", true)
            .unwrap_err()
            .to_string(),
        "Cargo.toml: no [package.metadata.sqlty] or [workspace.metadata.sqlty] table"
    );
}

#[test]
fn reports_values_of_the_wrong_type() {
    for (toml, message) in [
        ("dialet = 'mysql'", "unknown key 'dialet' in [tool.sqlty] (did you mean 'dialect'?)"),
        ("preview = 1", "[tool.sqlty] preview must be true or false"),
        ("query-format = 'sqlcc'", "unknown query-format 'sqlcc' (did you mean 'sqlc'?); expected one of: auto, aiosql, sqlc, pugsql, pgtyped, file"),
        ("overrides = 1", "[tool.sqlty] overrides must be an array of tables"),
        ("[[overrides]]\ninclude = 'a'", "[[tool.sqlty.overrides]] include must be a list of glob strings"),
        ("functions = 1", "[tool.sqlty] functions must be an array of tables"),
        ("functions = [{ import-path = 1 }]", "[[tool.sqlty.functions]] import-path must be a string"),
        ("format-command = 'ruff'", "[tool.sqlty] format-command must be a list of strings"),
        ("exclude = 'a'", "[tool.sqlty] exclude must be a list of glob strings"),
        ("rules = 1", "[tool.sqlty] rules must be a table of rule = severity"),
    ] {
        assert!(invalid(toml).contains(message), "{toml}: {}", invalid(toml));
    }
    for name in QUERY_FORMATS.iter().chain(&ROW_STYLES) {
        let key = if QUERY_FORMATS.contains(name) {
            "query-format"
        } else {
            "row-style"
        };
        assert!(validate(format!("{key} = '{name}'").parse().unwrap(), "x").is_ok());
    }
    let config = load(
        b"dialect = 'sqlite'\nformat-command = ['ruff']",
        "sqlty.toml",
        "sqlty.toml",
        true,
    );
    assert_eq!(
        config.unwrap().unwrap().table["dialect"].as_str(),
        Some("sqlite")
    );
}

#[test]
fn rarer_configs() {
    assert!(invalid("query-format = 1").contains("query-format must be a string"));
    let loaded = load(
        b"[tool]\nsqlty = 1\n",
        "pyproject.toml",
        "pyproject.toml",
        false,
    );
    assert!(matches!(loaded, Ok(None)));
}

#[test]
fn an_unsupported_python_reads_as_the_nearest_supported_one() {
    assert_eq!(supported_python((3, 10)), (3, 12));
    assert_eq!(supported_python((3, 13)), (3, 13));
    assert_eq!(supported_python((3, 16)), (3, 15));
}
