//! The `[tool.sqlty]` table as the Python host reads it: [`sqlty_config`], plus what only
//! Python can check, the type expressions of `types`, and the types a `driver` loads.
//!
//! ```
//! use sqlty_python::config::{load, LoadError};
//!
//! let config = load(b"[tool.sqlty]\ndialect = \"mysql\"\n", "pyproject.toml", "pyproject.toml", true)
//!     .unwrap()
//!     .unwrap();
//! assert_eq!(config.table["dialect"].as_str(), Some("mysql"));
//!
//! let typo = load(b"types = { DATE = \"list[\" }\n", "sqlty.toml", "sqlty.toml", true).unwrap_err();
//! assert!(typo.to_string().contains("is not a Python type expression"));
//! ```

use toml::{Table, Value};

pub use sqlty_config::*;

/// [`sqlty_config::load`], with the `types` of the table checked as Python.
pub fn load(
    data: &[u8],
    file_name: &str,
    source: &str,
    required: bool,
) -> Result<Option<Config>, LoadError> {
    let Some(config) = sqlty_config::load(data, file_name, source, required)? else {
        return Ok(None);
    };
    check_python_types(&config.table, source)?;
    Ok(Some(config))
}

/// [`sqlty_config::validate`], with the `types` of the table checked as Python.
pub fn validate(table: Table, source: &str) -> Result<Config, InvalidConfig> {
    let config = sqlty_config::validate(table, source)?;
    check_python_types(&config.table, source)?;
    Ok(config)
}

fn check_python_types(table: &Table, source: &str) -> Result<(), InvalidConfig> {
    let databases = table.get("databases").and_then(Value::as_table);
    let tables = databases
        .into_iter()
        .flatten()
        .filter_map(|(name, database)| {
            Some((
                format!("[tool.sqlty.databases.{name}.types]"),
                database.as_table()?,
            ))
        });
    for (place, table) in std::iter::once(("[tool.sqlty.types]".to_string(), table)).chain(tables) {
        if let Some((key, python)) = table
            .get("types")
            .and_then(Value::as_table)
            .into_iter()
            .flatten()
            .filter_map(|(key, python)| Some((key, python.as_str()?)))
            .find(|(_, python)| crate::parse::expression(python).is_none())
        {
            return Err(InvalidConfig(format!(
                "{source}: {place} {key} = {} is not a Python type expression",
                crate::unparse::repr_str(python)
            )));
        }
    }
    Ok(())
}

/// The `types` a `driver` adds in PostgreSQL, under the project's own: psycopg loads ranges
/// and multiranges as its own classes
/// (<https://www.psycopg.org/psycopg3/docs/basic/pgtypes.html>); asyncpg also loads
/// `json`/`jsonb` as `str` and bit strings and geometric types as its own classes
/// (<https://magicstack.github.io/asyncpg/current/usage.html#type-conversion>).
pub fn driver_types(driver: &str, dialect: &str) -> Vec<(String, String)> {
    const RANGES: [(&str, &str); 6] = [
        ("INT4", "int"),
        ("INT8", "int"),
        ("NUM", "decimal.Decimal"),
        ("DATE", "datetime.date"),
        ("TS", "datetime.datetime"),
        ("TSTZ", "datetime.datetime"),
    ];
    const ASYNCPG: [(&str, &str); 12] = [
        ("JSON", "str"),
        ("JSONB", "str"),
        ("BIT", "asyncpg.BitString"),
        ("VARBIT", "asyncpg.BitString"),
        ("POINT", "asyncpg.Point"),
        ("LINE", "asyncpg.Line"),
        ("LSEG", "asyncpg.LineSegment"),
        ("BOX", "asyncpg.Box"),
        ("PATH", "asyncpg.Path"),
        ("POLYGON", "asyncpg.Polygon"),
        ("CIRCLE", "asyncpg.Circle"),
        ("OID8", "int"),
    ];
    if dialect != "postgres" {
        return Vec::new();
    }
    let (range, multirange) = match driver {
        "psycopg" => (
            "psycopg.types.range.Range",
            Some("psycopg.types.multirange.Multirange"),
        ),
        "asyncpg" => ("asyncpg.Range", None),
        _ => return Vec::new(),
    };
    let ranges = RANGES.iter().flat_map(|(base, python)| {
        let multi = match multirange {
            Some(multirange) => format!("{multirange}[{python}]"),
            None => format!("list[{range}[{python}]]"),
        };
        [
            (format!("{base}RANGE"), format!("{range}[{python}]")),
            (format!("{base}MULTIRANGE"), multi),
        ]
    });
    let own = ASYNCPG
        .iter()
        .filter(|_| driver == "asyncpg")
        .map(|(sql, python)| (sql.to_string(), python.to_string()));
    ranges.chain(own).collect()
}
