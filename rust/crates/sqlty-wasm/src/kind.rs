use sqlty_sql::analyzer::SqlDialect;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Bool,
    Int { bits: u8, signed: bool },
    Float { bits: u8 },
    Decimal,
    Text,
    Bytes,
    Json,
    Date,
    Time,
    Timestamp,
    Uuid,
    Interval,
    Network,
    MacAddr,
    Oid,
    Geometry,
}

pub(crate) fn kind(dialect: Option<SqlDialect>, sql_type: &str) -> Option<Kind> {
    if matches!(dialect, Some(SqlDialect::MySql(_))) && sql_type == "TINYINT(1)" {
        return Some(Kind::Bool);
    }
    let name = sql_type.split_once('(').map_or(sql_type, |(name, _)| name);
    let int = |bits, signed| Some(Kind::Int { bits, signed });
    match name {
        "BOOLEAN" => Some(Kind::Bool),
        "TINYINT" => int(8, true),
        "SMALLINT" | "SMALLSERIAL" | "YEAR" => int(16, true),
        "MEDIUMINT" => int(24, true),
        "INT" | "SERIAL" => int(32, true),
        "BIGINT" | "BIGSERIAL" | "UNSIGNED_BIG_INT" => int(64, true),
        "UTINYINT" => int(8, false),
        "USMALLINT" => int(16, false),
        "UMEDIUMINT" => int(24, false),
        "UINT" => int(32, false),
        "OID" => Some(Kind::Oid),
        "GEOMETRY" | "POINT" | "LINESTRING" | "POLYGON" | "MULTIPOINT" | "MULTILINESTRING"
        | "MULTIPOLYGON" | "GEOMETRYCOLLECTION" => Some(Kind::Geometry),
        "UBIGINT" => int(64, false),
        "FLOAT" | "UFLOAT" => Some(Kind::Float { bits: 32 }),
        "DOUBLE" | "DOUBLE_PRECISION" | "UDOUBLE" => Some(Kind::Float { bits: 64 }),
        "DECIMAL" => Some(Kind::Decimal),
        "CHAR" | "VARCHAR" | "TEXT" | "CITEXT" | "NAME" | "ENUM" | "SET" => Some(Kind::Text),
        "BIT" if matches!(dialect, Some(SqlDialect::MySql(_))) => Some(Kind::Bytes),
        "BINARY" | "VARBINARY" | "BLOB" => Some(Kind::Bytes),
        "JSONB" if dialect == Some(SqlDialect::Sqlite) => Some(Kind::Bytes),
        "JSON" | "JSONB" => Some(Kind::Json),
        "DATE" => Some(Kind::Date),
        "TIME" => Some(Kind::Time),
        "DATETIME" | "TIMESTAMP" | "TIMESTAMPTZ" => Some(Kind::Timestamp),
        "UUID" => Some(Kind::Uuid),
        "INTERVAL" => Some(Kind::Interval),
        "INET" | "CIDR" => Some(Kind::Network),
        "MACADDR" => Some(Kind::MacAddr),
        _ => None,
    }
}
