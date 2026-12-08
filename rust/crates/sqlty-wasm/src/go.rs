use sqlty_sql::analyzer::SqlDialect;

use crate::kind::{kind, Kind};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Driver {
    MySql,
    Sqlite,
    Pgx,
}

impl Driver {
    fn of(dialect: Option<SqlDialect>) -> Self {
        match dialect {
            Some(SqlDialect::MySql) => Self::MySql,
            Some(SqlDialect::Sqlite) => Self::Sqlite,
            _ => Self::Pgx,
        }
    }
}

const TEXT: &[&str] = &["string", "[]byte"];
const BYTES: &[&str] = &["[]byte", "string"];
const WIDTHS: [u8; 4] = [8, 16, 32, 64];

fn by_sql_type(dialect: Option<SqlDialect>, sql_type: &str) -> Option<Vec<String>> {
    if let Some(element) = sql_type
        .strip_prefix("ARRAY<")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        let elements = by_sql_type(dialect, element)?;
        return Some(elements.iter().map(|e| format!("[]{e}")).collect());
    }
    go(Driver::of(dialect), kind(dialect, sql_type)?)
}

fn go(driver: Driver, kind: Kind) -> Option<Vec<String>> {
    let named: &[&str] = match (kind, driver) {
        (Kind::Int { .. }, Driver::Sqlite) => &["int64", "int"],
        (
            Kind::Int {
                bits,
                signed: false,
            },
            Driver::Pgx,
        ) => return Some(integers(bits, false).into_iter().take(1).collect()),
        (Kind::Int { bits, signed }, _) => return Some(integers(bits, signed)),
        (Kind::Bool, Driver::MySql) => {
            return Some([vec!["bool".to_string()], integers(8, true)].concat())
        }
        (Kind::Bool, _) => &["bool"],
        (Kind::Float { bits: 32 }, Driver::MySql | Driver::Pgx) => &["float32", "float64"],
        (Kind::Float { .. }, _) => &["float64"],
        (Kind::Decimal, Driver::MySql) => &["string", "[]byte", "float64"],
        (Kind::Decimal, Driver::Sqlite) => &["float64", "string"],
        (Kind::Decimal, Driver::Pgx) => &["pgtype.Numeric", "float64", "string"],
        (Kind::Text, _) | (Kind::Time, Driver::MySql) => TEXT,
        (Kind::Json | Kind::Uuid, Driver::Sqlite) => TEXT,
        (Kind::Bytes | Kind::Json, Driver::MySql) | (Kind::Bytes, Driver::Sqlite) => BYTES,
        (Kind::Bytes, Driver::Pgx) => &["[]byte"],
        (Kind::Date | Kind::Timestamp, Driver::MySql) => &["time.Time", "string", "[]byte"],
        (Kind::Date | Kind::Timestamp, Driver::Sqlite) => &["time.Time", "string"],
        (Kind::Date | Kind::Timestamp, Driver::Pgx) => &["time.Time"],
        (Kind::Time, Driver::Sqlite) => &["string"],
        (Kind::Uuid, Driver::Pgx) => &["pgtype.UUID", "uuid.UUID", "[16]byte", "string"],
        (Kind::Interval, Driver::Pgx) => &["pgtype.Interval", "time.Duration"],
        (Kind::Network, Driver::Pgx) => &["netip.Prefix", "netip.Addr", "net.IPNet", "net.IP"],
        (Kind::MacAddr, Driver::Pgx) => &["net.HardwareAddr"],
        _ => return None,
    };
    Some(owned(named))
}

fn integers(bits: u8, signed: bool) -> Vec<String> {
    let wider = |than: u8| WIDTHS.into_iter().filter(move |&width| width > than);
    let mut found: Vec<String> = match signed {
        true => wider(bits - 1).map(|width| format!("int{width}")).collect(),
        false => {
            let mut found: Vec<String> = wider(bits - 1).map(unsigned).collect();
            found.push("uint".to_string());
            found.extend(wider(bits).map(|width| format!("int{width}")));
            found
        }
    };
    if signed || bits < 64 {
        found.push("int".to_string());
    }
    found
}

fn unsigned(bits: u8) -> String {
    match bits {
        8 => "byte".to_string(),
        _ => format!("uint{bits}"),
    }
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
    if dialect == Some(SqlDialect::Sqlite) && sql_type == "BOOLEAN" {
        found.extend(owned(&["int64", "int"]));
    }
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
        Some(SqlDialect::MySql | SqlDialect::Sqlite) => index.to_string(),
        _ => format!("${index}"),
    }
}

pub(crate) fn database(dialect: Option<SqlDialect>, named: &str) -> &str {
    match dialect {
        Some(SqlDialect::Postgres) => "PostgreSQL",
        Some(SqlDialect::MySql) => "MySQL",
        Some(SqlDialect::Sqlite) => "SQLite",
        _ => named,
    }
}
