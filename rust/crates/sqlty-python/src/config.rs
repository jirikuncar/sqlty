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

/// The `types` a `driver` adds in `dialect`, under the project's own: the SQL types its
/// definition says it loads as other Python types than the reference driver's.
pub fn driver_types(driver: &str, dialect: &str) -> Vec<(String, String)> {
    sqlty_drivers::find(sqlty_drivers::Language::Python, driver)
        .filter(|driver| driver.serves(dialect))
        .into_iter()
        .flat_map(sqlty_drivers::Driver::reads)
        .map(|(sql, python)| (sql.to_string(), python.to_string()))
        .collect()
}
