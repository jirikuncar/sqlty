use super::dialect::SqlDialect;

/// A SQL type as the analyzer spells it: what a host reads to choose a type of its own language.
///
/// ```
/// use sqlty_sql::analyzer::{ColumnType, SqlDialect};
/// let prices = ColumnType::new("ARRAY<DECIMAL(10, 2)>");
/// let price = prices.element().unwrap();
/// assert_eq!((price.name(), price.element()), ("DECIMAL", None));
/// assert_eq!(price.kind(Some(SqlDialect::POSTGRES)), Some("decimal"));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnType<'t>(&'t str);

impl<'t> ColumnType<'t> {
    /// The type spelled `text`.
    pub fn new(text: &'t str) -> Self {
        ColumnType(text)
    }

    /// The whole type, e.g. `DECIMAL(10, 2)`.
    pub fn text(self) -> &'t str {
        self.0
    }

    /// The type without its size, e.g. `DECIMAL`.
    pub fn name(self) -> &'t str {
        match self.0.split_once('(') {
            Some((name, _)) if self.0.ends_with(')') => name.trim(),
            _ => self.0.trim(),
        }
    }

    /// The type of an array's elements.
    pub fn element(self) -> Option<Self> {
        let element = self.0.strip_prefix("ARRAY<")?.strip_suffix('>')?;
        Some(ColumnType(element))
    }

    /// The type of the elements of arrays in arrays, or the type itself.
    pub fn innermost(self) -> Self {
        let inner = std::iter::successors(Some(self), |array| array.element());
        inner.last().unwrap_or(self)
    }

    /// The group of types that drivers load alike, e.g. `int32`: a key of the driver definitions.
    pub fn kind(self, dialect: Option<SqlDialect>) -> Option<&'static str> {
        let mysql = matches!(dialect, Some(SqlDialect::MySql(_)));
        let mariadb = dialect == Some(SqlDialect::MARIADB);
        let name = self.0.split_once('(').map_or(self.0, |(name, _)| name);
        Some(match name {
            "TINYINT" if mysql && self.0 == "TINYINT(1)" => "bool",
            "BIT" if mysql => "bytes",
            "UUID" | "INET4" | "INET6" if mariadb => "text",
            "VECTOR" if mariadb => "bytes",
            "JSONB" if dialect == Some(SqlDialect::Sqlite) => "bytes",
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
            "BINARY" | "VARBINARY" | "BLOB" => "bytes",
            "JSON" | "JSONB" => "json",
            "DATE" => "date",
            "TIME" => "time",
            "DATETIME" | "TIMESTAMP" | "TIMESTAMPTZ" => "timestamp",
            "UUID" => "uuid",
            "INTERVAL" => "interval",
            "INET" | "CIDR" => "network",
            "MACADDR" => "macaddr",
            _ => return None,
        })
    }
}
