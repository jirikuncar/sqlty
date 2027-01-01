use super::dialect::SqlDialect;
use super::sql_type::ANY;
use crate::values::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Integer,
    Float,
    Decimal,
    Boolean,
    Text,
    Bytes,
    Any,
    Date,
    Time,
    Timestamp,
    Interval,
    Uuid,
    Inet,
    Cidr,
    Hstore,
    Record,
}

impl Kind {
    pub(super) const ALL: [Kind; 16] = [
        Kind::Integer,
        Kind::Float,
        Kind::Decimal,
        Kind::Boolean,
        Kind::Text,
        Kind::Bytes,
        Kind::Any,
        Kind::Date,
        Kind::Time,
        Kind::Timestamp,
        Kind::Interval,
        Kind::Uuid,
        Kind::Inet,
        Kind::Cidr,
        Kind::Hstore,
        Kind::Record,
    ];

    pub(super) fn python(self) -> &'static str {
        match self {
            Kind::Integer => "int",
            Kind::Float => "float",
            Kind::Decimal => "decimal.Decimal",
            Kind::Boolean => "bool",
            Kind::Text => "str",
            Kind::Bytes => "bytes",
            Kind::Any => ANY,
            Kind::Date => "datetime.date",
            Kind::Time => "datetime.time",
            Kind::Timestamp => "datetime.datetime",
            Kind::Interval => "datetime.timedelta",
            Kind::Uuid => "uuid.UUID",
            Kind::Inet => {
                "ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface"
            }
            Kind::Cidr => "ipaddress.IPv4Network | ipaddress.IPv6Network",
            Kind::Hstore => "dict[str, str | None]",
            Kind::Record => "tuple[typing.Any, ...]",
        }
    }

    pub(super) fn read(python: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.python() == python)
    }

    pub(super) fn is_number(self) -> bool {
        matches!(
            self,
            Kind::Integer | Kind::Float | Kind::Decimal | Kind::Boolean
        )
    }

    pub(super) fn of_value(value: &Value) -> Kind {
        match value {
            Value::Str(_) => Kind::Text,
            Value::Int(_) => Kind::Integer,
        }
    }

    pub(super) fn decimal(dialect: SqlDialect) -> Kind {
        match dialect {
            SqlDialect::Sqlite | SqlDialect::Other("oracle") => Kind::Float,
            _ => Kind::Decimal,
        }
    }

    pub(super) fn of_name(name: &str, dialect: SqlDialect) -> Option<Kind> {
        match name {
            "DECIMAL" | "NUMERIC" | "UDECIMAL" | "BIGDECIMAL" | "DECFLOAT" => {
                Some(Kind::decimal(dialect))
            }
            _ => dialect_kind(name, dialect)
                .or_else(|| common_kind(name))
                .or_else(|| (dialect == SqlDialect::Sqlite).then(|| affinity(name))?),
        }
    }
}

fn dialect_kind(name: &str, dialect: SqlDialect) -> Option<Kind> {
    match dialect {
        SqlDialect::Postgres(_) => postgres_kind(name),
        SqlDialect::MySql(_) => mysql_kind(name, dialect),
        SqlDialect::Sqlite => sqlite_kind(name),
        _ => None,
    }
}

fn postgres_kind(name: &str) -> Option<Kind> {
    match name {
        "HSTORE" => Some(Kind::Hstore),
        "LTREE" | "LQUERY" | "LTXTQUERY" | "QUERY_INT" | "VECTOR" | "HALFVEC" | "SPARSEVEC"
        | "GEOMETRY" | "GEOGRAPHY" | "BOX2D" | "BOX3D" | "POINT" | "LINE" | "LSEG" | "BOX"
        | "PATH" | "POLYGON" | "CIRCLE" => Some(Kind::Text),
        _ => None,
    }
}

fn mysql_kind(name: &str, dialect: SqlDialect) -> Option<Kind> {
    match name {
        "BIT" | "VARBIT" | "GEOMETRY" | "POINT" | "LINESTRING" | "POLYGON" | "MULTIPOINT"
        | "MULTILINESTRING" | "MULTIPOLYGON" | "GEOMETRYCOLLECTION" => Some(Kind::Bytes),
        "SET" => Some(Kind::Text),
        "UUID" | "INET4" | "INET6" if dialect == SqlDialect::MARIADB => Some(Kind::Text),
        "VECTOR" if dialect == SqlDialect::MARIADB => Some(Kind::Bytes),
        _ => None,
    }
}

fn sqlite_kind(name: &str) -> Option<Kind> {
    match name {
        "DATE" | "TIME" | "TIMETZ" | "TIMESTAMP" | "TIMESTAMPTZ" | "DATETIME" | "UUID" => {
            Some(Kind::Text)
        }
        "BOOLEAN" | "BOOL" => Some(Kind::Integer),
        _ => None,
    }
}

fn common_kind(name: &str) -> Option<Kind> {
    Some(match name {
        "INT" | "INTEGER" | "BIGINT" | "SMALLINT" | "TINYINT" | "MEDIUMINT" | "YEAR" | "SIGNED"
        | "UNSIGNED" | "UTINYINT" | "USMALLINT" | "UMEDIUMINT" | "UINT" | "UBIGINT" | "INT128"
        | "UINT128" | "INT256" | "UINT256" | "OID" | "SERIAL" | "SMALLSERIAL" | "BIGSERIAL" => {
            Kind::Integer
        }
        "FLOAT" | "DOUBLE" | "REAL" | "UDOUBLE" => Kind::Float,
        "TEXT" | "VARCHAR" | "CHAR" | "STRING" | "NAME" | "ENUM" | "CITEXT" | "BPCHAR" | "XML"
        | "MONEY" | "TSVECTOR" | "TSQUERY" | "MACADDR" | "MACADDR8" | "PG_NODE_TREE"
        | "ACLITEM" | "\"CHAR\"" | "OID8" | "XID" | "XID8" | "PG_LSN" | "PG_SNAPSHOT"
        | "TXID_SNAPSHOT" | "CID" | "CSTRING" | "REGPROC" | "REGPROCEDURE" | "REGOPER"
        | "REGOPERATOR" | "REGCLASS" | "REGTYPE" | "REGCONFIG" | "REGDICTIONARY"
        | "REGNAMESPACE" | "REGROLE" | "REGCOLLATION" | "REGDATABASE" | "TID" | "ANYARRAY"
        | "INT2VECTOR" | "OIDVECTOR" | "BIT" | "VARBIT" => Kind::Text,
        "INET" => Kind::Inet,
        "CIDR" => Kind::Cidr,
        "BOOLEAN" | "BOOL" => Kind::Boolean,
        "DATE" => Kind::Date,
        "TIMESTAMP" | "TIMESTAMPTZ" | "DATETIME" => Kind::Timestamp,
        "TIME" | "TIMETZ" => Kind::Time,
        "INTERVAL" => Kind::Interval,
        "JSON" | "JSONB" => Kind::Any,
        "RECORD" => Kind::Record,
        "UUID" => Kind::Uuid,
        "BYTEA" | "BLOB" | "BINARY" | "VARBINARY" => Kind::Bytes,
        _ => return None,
    })
}

fn affinity(name: &str) -> Option<Kind> {
    const AFFINITIES: [(&[&str], Kind); 4] = [
        (&["INT"], Kind::Integer),
        (&["CHAR", "CLOB", "TEXT"], Kind::Text),
        (&["BLOB"], Kind::Bytes),
        (&["REAL", "FLOA", "DOUB"], Kind::Float),
    ];
    let name = name.to_ascii_uppercase();
    if name.is_empty() || name == "ANY" {
        return None;
    }
    let found = { AFFINITIES.iter() }.find(|(parts, _)| parts.iter().any(|p| name.contains(p)));
    Some(found.map_or(Kind::Float, |(_, kind)| *kind))
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use sqlty_drivers::{baseline, Language};

    use super::*;

    #[test]
    fn reference_drivers_agree_with_the_kinds() {
        let names = [
            "POINT",
            "LINE",
            "LSEG",
            "BOX",
            "PATH",
            "POLYGON",
            "CIRCLE",
            "BIT",
            "VARBIT",
            "SET",
            "GEOMETRY",
            "DATE",
            "TIME",
            "TIMETZ",
            "TIMESTAMP",
            "DATETIME",
            "BOOLEAN",
            "UUID",
        ];
        for dialect in [SqlDialect::POSTGRES, SqlDialect::MYSQL, SqlDialect::Sqlite] {
            for name in names {
                let read = baseline(Language::Python, dialect.name(), name);
                let kind = Kind::of_name(name, dialect).map(Kind::python);
                match (name, dialect) {
                    ("TIME", SqlDialect::MySql(_)) => assert_ne!(read, kind),
                    _ => assert_eq!(read.or(kind), kind, "{name} {dialect:?}"),
                }
            }
        }
    }

    #[test]
    fn a_host_spelling_reads_back_as_its_kind() {
        for kind in Kind::ALL {
            assert_eq!(Kind::read(kind.python()), Some(kind));
        }
    }
}
