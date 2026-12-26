use sqlty_sql::analyzer::SqlDialect;

pub(crate) fn kind(dialect: Option<SqlDialect>, sql_type: &str) -> Option<&'static str> {
    if matches!(dialect, Some(SqlDialect::MySql(_))) && sql_type == "TINYINT(1)" {
        return Some("bool");
    }
    let mariadb = dialect == Some(SqlDialect::MARIADB);
    let name = sql_type.split_once('(').map_or(sql_type, |(name, _)| name);
    Some(match name {
        "BOOLEAN" => "bool",
        "TINYINT" => "int8",
        "SMALLINT" | "SMALLSERIAL" | "YEAR" => "int16",
        "MEDIUMINT" => "int24",
        "INT" | "SERIAL" => "int32",
        "BIGINT" | "BIGSERIAL" | "UNSIGNED_BIG_INT" => "int64",
        "UTINYINT" => "uint8",
        "USMALLINT" => "uint16",
        "UMEDIUMINT" => "uint24",
        "UINT" => "uint32",
        "UBIGINT" => "uint64",
        "OID" => "oid",
        "GEOMETRY" | "POINT" | "LINESTRING" | "POLYGON" | "MULTIPOINT" | "MULTILINESTRING"
        | "MULTIPOLYGON" | "GEOMETRYCOLLECTION" => "geometry",
        "FLOAT" | "UFLOAT" => "float32",
        "DOUBLE" | "DOUBLE_PRECISION" | "UDOUBLE" => "float64",
        "DECIMAL" => "decimal",
        "CHAR" | "VARCHAR" | "TEXT" | "CITEXT" | "NAME" | "ENUM" | "SET" => "text",
        "BIT" if matches!(dialect, Some(SqlDialect::MySql(_))) => "bytes",
        "BINARY" | "VARBINARY" | "BLOB" => "bytes",
        "JSONB" if dialect == Some(SqlDialect::Sqlite) => "bytes",
        "JSON" | "JSONB" => "json",
        "DATE" => "date",
        "TIME" => "time",
        "DATETIME" | "TIMESTAMP" | "TIMESTAMPTZ" => "timestamp",
        "UUID" | "INET4" | "INET6" if mariadb => "text",
        "VECTOR" if mariadb => "bytes",
        "UUID" => "uuid",
        "INTERVAL" => "interval",
        "INET" | "CIDR" => "network",
        "MACADDR" => "macaddr",
        _ => return None,
    })
}
