use sqlty_drivers::{by_dialect, Driver, Language};
use sqlty_sql::analyzer::SqlDialect;

use crate::kind::kind;

const TEXT: &[&str] = &["string", "[]byte"];

fn driver(dialect: Option<SqlDialect>) -> Option<&'static Driver> {
    by_dialect(Language::Go, name(dialect))
}

fn name(dialect: Option<SqlDialect>) -> &'static str {
    dialect.map_or("postgres", SqlDialect::name)
}

fn by_sql_type(dialect: Option<SqlDialect>, sql_type: &str) -> Option<Vec<String>> {
    if let Some(element) = sql_type
        .strip_prefix("ARRAY<")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        let elements = by_sql_type(dialect, element)?;
        return Some(elements.iter().map(|e| format!("[]{e}")).collect());
    }
    driver(dialect)?
        .read(name(dialect), sql_type, kind(dialect, sql_type))
        .map(owned)
}

fn owned(types: &[&str]) -> Vec<String> {
    types.iter().map(ToString::to_string).collect()
}

pub(crate) fn scans(
    dialect: Option<SqlDialect>,
    sql_type: &str,
    python_type: Option<&str>,
) -> Option<Vec<String>> {
    by_sql_type(dialect, sql_type).or_else(|| {
        python_type
            .is_some_and(|python| {
                python.starts_with("typing.Literal['") || python.starts_with("typing.Literal[\"")
            })
            .then(|| owned(TEXT))
    })
}

pub(crate) fn binds(dialect: Option<SqlDialect>, sql_type: &str) -> Option<Vec<String>> {
    let mut found = by_sql_type(dialect, sql_type)?;
    let extra = driver(dialect).and_then(|driver| driver.binds(name(dialect), sql_type));
    found.extend(extra.map(owned).unwrap_or_default());
    Some(found)
}

pub(crate) fn field(best: &str, nullable: bool) -> String {
    if nullable && !best.starts_with("pgtype.") {
        format!("*{best}")
    } else {
        best.to_string()
    }
}

pub(crate) fn placeholder(dialect: Option<SqlDialect>, index: usize) -> String {
    match dialect {
        Some(SqlDialect::MySql(_) | SqlDialect::Sqlite) => index.to_string(),
        _ => format!("${index}"),
    }
}

pub(crate) fn database(dialect: Option<SqlDialect>, named: &str) -> &str {
    match dialect {
        Some(dialect @ (SqlDialect::Postgres(_) | SqlDialect::MySql(_) | SqlDialect::Sqlite)) => {
            dialect.database()
        }
        _ => named,
    }
}
