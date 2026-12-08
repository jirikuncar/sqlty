use sqlty_sql::analyzer::SqlDialect;

const TEXT: &[&str] = &["string", "[]byte"];
const BYTES: &[&str] = &["[]byte", "string"];

const MYSQL: &[(&str, &[&str])] = &[
    (
        "TINYINT(1)",
        &["bool", "int8", "int16", "int32", "int64", "int"],
    ),
    (
        "BOOLEAN",
        &["bool", "int8", "int16", "int32", "int64", "int"],
    ),
    ("TINYINT", &["int8", "int16", "int32", "int64", "int"]),
    ("SMALLINT", &["int16", "int32", "int64", "int"]),
    ("MEDIUMINT", &["int32", "int64", "int"]),
    ("INT", &["int32", "int64", "int"]),
    ("BIGINT", &["int64", "int"]),
    ("YEAR", &["int16", "int32", "int64", "int"]),
    (
        "UTINYINT",
        &[
            "byte", "uint16", "uint32", "uint64", "uint", "int16", "int32", "int64", "int",
        ],
    ),
    (
        "USMALLINT",
        &[
            "uint16", "uint32", "uint64", "uint", "int32", "int64", "int",
        ],
    ),
    (
        "UMEDIUMINT",
        &["uint32", "uint64", "uint", "int32", "int64", "int"],
    ),
    ("UINT", &["uint32", "uint64", "uint", "int64", "int"]),
    ("UBIGINT", &["uint64", "uint"]),
    ("BIT", &["[]byte"]),
    ("FLOAT", &["float32", "float64"]),
    ("DOUBLE", &["float64"]),
    ("DECIMAL", &["string", "[]byte", "float64"]),
    ("CHAR", TEXT),
    ("VARCHAR", TEXT),
    ("TEXT", TEXT),
    ("ENUM", TEXT),
    ("SET", TEXT),
    ("JSON", BYTES),
    ("BINARY", BYTES),
    ("VARBINARY", BYTES),
    ("BLOB", BYTES),
    ("DATE", &["time.Time", "string", "[]byte"]),
    ("DATETIME", &["time.Time", "string", "[]byte"]),
    ("TIMESTAMPTZ", &["time.Time", "string", "[]byte"]),
    ("TIME", TEXT),
];

const SQLITE: &[(&str, &[&str])] = &[
    ("INT", &["int64", "int"]),
    ("TINYINT", &["int64", "int"]),
    ("SMALLINT", &["int64", "int"]),
    ("MEDIUMINT", &["int64", "int"]),
    ("BIGINT", &["int64", "int"]),
    ("UNSIGNED_BIG_INT", &["int64", "int"]),
    ("BOOLEAN", &["bool"]),
    ("FLOAT", &["float64"]),
    ("DOUBLE", &["float64"]),
    ("DOUBLE_PRECISION", &["float64"]),
    ("DECIMAL", &["float64", "string"]),
    ("CHAR", TEXT),
    ("VARCHAR", TEXT),
    ("TEXT", TEXT),
    ("JSON", TEXT),
    ("UUID", TEXT),
    ("VARBINARY", BYTES),
    ("DATE", &["time.Time", "string"]),
    ("DATETIME", &["time.Time", "string"]),
    ("TIMESTAMP", &["time.Time", "string"]),
    ("TIME", &["string"]),
];

const PGX: &[(&str, &[&str])] = &[
    ("BIGINT", &["int64", "int"]),
    ("BIGSERIAL", &["int64", "int"]),
    ("INT", &["int32", "int64", "int"]),
    ("SERIAL", &["int32", "int64", "int"]),
    ("SMALLINT", &["int16", "int32", "int64", "int"]),
    ("SMALLSERIAL", &["int16", "int32", "int64", "int"]),
    ("TEXT", TEXT),
    ("VARCHAR", TEXT),
    ("CHAR", TEXT),
    ("CITEXT", TEXT),
    ("NAME", TEXT),
    ("BOOLEAN", &["bool"]),
    ("DOUBLE", &["float64"]),
    ("FLOAT", &["float32", "float64"]),
    ("DECIMAL", &["pgtype.Numeric", "float64", "string"]),
    ("TIMESTAMPTZ", &["time.Time"]),
    ("TIMESTAMP", &["time.Time"]),
    ("DATE", &["time.Time"]),
    ("UUID", &["pgtype.UUID", "uuid.UUID", "[16]byte", "string"]),
    ("VARBINARY", &["[]byte"]),
    ("INTERVAL", &["pgtype.Interval", "time.Duration"]),
    (
        "INET",
        &["netip.Prefix", "netip.Addr", "net.IPNet", "net.IP"],
    ),
    (
        "CIDR",
        &["netip.Prefix", "netip.Addr", "net.IPNet", "net.IP"],
    ),
    ("MACADDR", &["net.HardwareAddr"]),
    ("OID", &["uint32"]),
];

fn by_sql_type(dialect: Option<SqlDialect>, sql_type: &str) -> Option<Vec<String>> {
    if let Some(element) = sql_type
        .strip_prefix("ARRAY<")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        let elements = by_sql_type(dialect, element)?;
        return Some(elements.iter().map(|e| format!("[]{e}")).collect());
    }
    let name = sql_type.split_once('(').map_or(sql_type, |(name, _)| name);
    let table = match dialect {
        Some(SqlDialect::MySql) => MYSQL,
        Some(SqlDialect::Sqlite) => SQLITE,
        _ => PGX,
    };
    let find = |key: &str| table.iter().find(|(spelled, _)| *spelled == key);
    find(sql_type)
        .or_else(|| find(name))
        .map(|(_, types)| owned(types))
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
