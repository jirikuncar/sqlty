use sqlty_python::config::*;

#[test]
fn types_must_be_python_type_expressions() {
    let invalid = |toml: &str| {
        let loaded = load(toml.as_bytes(), "sqlty.toml", "sqlty.toml", true);
        let validated = validate(toml.parse().unwrap(), "sqlty.toml");
        assert_eq!(loaded.unwrap_err().to_string(), validated.unwrap_err().0);
        validate(toml.parse().unwrap(), "sqlty.toml").unwrap_err().0
    };
    assert_eq!(
        invalid("types = { DATE = \"list[\" }"),
        "sqlty.toml: [tool.sqlty.types] DATE = 'list[' is not a Python type expression"
    );
    assert_eq!(
        invalid("[databases.a.types]\nDATE = \"list[\""),
        "sqlty.toml: [tool.sqlty.databases.a.types] DATE = 'list[' is not a Python type expression"
    );
    assert!(invalid("dialect = 'duck'").contains("did you mean 'duckdb'?"));
    let python = "types = { DATE = \"datetime.date\" }";
    assert!(validate(python.parse().unwrap(), "sqlty.toml").is_ok());
    assert!(load(b"[project]", "pyproject.toml", "pyproject.toml", false) == Ok(None));
}

#[test]
fn drivers_add_types_only_in_postgres() {
    assert!(driver_types("psycopg", "mysql").is_empty());
    assert!(driver_types("psycopg2", "postgres").is_empty());
    assert!(driver_types("asyncpg", "postgres").contains(&("JSON".into(), "str".into())));
}

#[test]
fn every_row_style_name_parses_to_itself() {
    use sqlty_python::row_types::RowStyle;
    for name in ROW_STYLES {
        assert_eq!(RowStyle::parse(name).map(RowStyle::name), Some(name));
    }
    assert_eq!(RowStyle::parse("record"), None);
}
