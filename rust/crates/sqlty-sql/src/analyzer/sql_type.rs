use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::LazyLock;

use rustc_hash::FxHashMap;
use sqlparser::ast::{ArrayElemTypeDef, DataType, StructField};
use sqlparser::parser::Parser;

use super::dialect::SqlDialect;

pub(super) const ANY: &str = "typing.Any";
pub(super) const DECIMAL: &str = "decimal.Decimal";
const INET: &str = "ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface";
const CIDR: &str = "ipaddress.IPv4Network | ipaddress.IPv6Network";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SqlType {
    Scalar(String),
    Array {
        element: Option<Box<SqlType>>,
        size: Option<u64>,
    },
    Row(Vec<(Option<String>, SqlType)>),
    Struct(Vec<(String, SqlType)>),
    Map(Box<SqlType>, Box<SqlType>),
    Union(Vec<(String, SqlType)>),
    Interval,
    Unmapped(String),
}

const UNMAPPED_BUILTINS: [&str; 12] = [
    "INT4RANGE",
    "INT8RANGE",
    "NUMRANGE",
    "TSRANGE",
    "TSTZRANGE",
    "DATERANGE",
    "INT4MULTIRANGE",
    "INT8MULTIRANGE",
    "NUMMULTIRANGE",
    "TSMULTIRANGE",
    "TSTZMULTIRANGE",
    "DATEMULTIRANGE",
];

pub(crate) fn is_unmapped_builtin(dt: &DataType, dialect: SqlDialect) -> bool {
    match SqlType::of(dt, dialect) {
        SqlType::Unmapped(_) => true,
        SqlType::Scalar(name) => {
            let base = name.split('(').next().unwrap_or_default();
            dialect == SqlDialect::Postgres && UNMAPPED_BUILTINS.contains(&base)
        }
        _ => false,
    }
}

pub(crate) fn canonical_type(dt: &DataType, dialect: SqlDialect) -> String {
    SqlType::of(dt, dialect).to_string()
}

pub(super) fn python_type(sql_type: &str, dialect: SqlDialect) -> Option<String> {
    SqlType::parse(sql_type).python(dialect)
}

impl SqlType {
    #[deny(clippy::wildcard_enum_match_arm)]
    #[expect(clippy::too_many_lines, reason = "split it, never grow it")]
    pub(crate) fn of(dt: &DataType, dialect: SqlDialect) -> SqlType {
        let of = |dt: &DataType| SqlType::of(dt, dialect);
        match dt {
            DataType::Array(element) => match element {
                ArrayElemTypeDef::None => SqlType::Array {
                    element: None,
                    size: None,
                },
                ArrayElemTypeDef::AngleBracket(inner)
                | ArrayElemTypeDef::Parenthesis(inner)
                | ArrayElemTypeDef::ParenthesisNotNull(inner) => SqlType::Array {
                    element: Some(Box::new(of(inner))),
                    size: None,
                },
                ArrayElemTypeDef::SquareBracket(inner, size)
                | ArrayElemTypeDef::Qualified(inner, size) => SqlType::Array {
                    element: Some(Box::new(of(inner))),
                    size: *size,
                },
            },
            DataType::Struct(fields, _) => SqlType::Struct(
                fields
                    .iter()
                    .enumerate()
                    .map(|(i, field)| (field_name(field, i), of(&field.field_type)))
                    .collect(),
            ),
            DataType::Tuple(fields) => SqlType::Row(
                fields
                    .iter()
                    .map(|field| {
                        let name = field.field_name.as_ref().map(|name| name.value.clone());
                        (name, of(&field.field_type))
                    })
                    .collect(),
            ),
            DataType::Map(key, value, _) => SqlType::Map(Box::new(of(key)), Box::new(of(value))),
            DataType::Union(fields) => SqlType::Union(
                fields
                    .iter()
                    .map(|field| (field.field_name.value.clone(), of(&field.field_type)))
                    .collect(),
            ),
            DataType::Interval { .. } => SqlType::Interval,
            DataType::Nullable(inner) | DataType::LowCardinality(inner) => of(inner),
            DataType::Collate(inner, _) | DataType::Zerofill(inner) => of(inner),
            DataType::Custom(name, args) => {
                let text = name.to_string().to_uppercase();
                let args: Vec<String> = args.iter().map(ToString::to_string).collect();
                custom(&text, &args, dialect)
                    .unwrap_or_else(|| SqlType::Scalar(scalar(dt, dialect)))
            }
            DataType::Table(_)
            | DataType::NamedTable { .. }
            | DataType::Nested(_)
            | DataType::Object(_)
            | DataType::Unspecified
            | DataType::Trigger
            | DataType::AnyType => SqlType::Unmapped(scalar(dt, dialect)),
            DataType::Character(_)
            | DataType::Char(_)
            | DataType::CharacterVarying(_)
            | DataType::CharVarying(_)
            | DataType::Varchar(_)
            | DataType::Nvarchar(_)
            | DataType::Uuid
            | DataType::CharacterLargeObject(_)
            | DataType::CharLargeObject(_)
            | DataType::Clob(_)
            | DataType::Binary(_)
            | DataType::Varbinary(_)
            | DataType::Blob(_)
            | DataType::TinyBlob
            | DataType::MediumBlob
            | DataType::LongBlob
            | DataType::Bytes(_)
            | DataType::Numeric(_)
            | DataType::Decimal(_)
            | DataType::DecimalUnsigned(_)
            | DataType::BigNumeric(_)
            | DataType::BigDecimal(_)
            | DataType::Dec(_)
            | DataType::DecUnsigned(_)
            | DataType::Float(_)
            | DataType::FloatUnsigned(_)
            | DataType::TinyInt(_)
            | DataType::TinyIntUnsigned(_)
            | DataType::UTinyInt
            | DataType::Int2(_)
            | DataType::Int2Unsigned(_)
            | DataType::SmallInt(_)
            | DataType::SmallIntUnsigned(_)
            | DataType::USmallInt
            | DataType::MediumInt(_)
            | DataType::MediumIntUnsigned(_)
            | DataType::Int(_)
            | DataType::Int4(_)
            | DataType::Int8(_)
            | DataType::Int16
            | DataType::Int32
            | DataType::Int64
            | DataType::Int128
            | DataType::Int256
            | DataType::Integer(_)
            | DataType::IntUnsigned(_)
            | DataType::Int4Unsigned(_)
            | DataType::IntegerUnsigned(_)
            | DataType::HugeInt
            | DataType::UHugeInt
            | DataType::UInt8
            | DataType::UInt16
            | DataType::UInt32
            | DataType::UInt64
            | DataType::UInt128
            | DataType::UInt256
            | DataType::BigInt(_)
            | DataType::BigIntUnsigned(_)
            | DataType::UBigInt
            | DataType::Int8Unsigned(_)
            | DataType::Signed
            | DataType::SignedInteger
            | DataType::Unsigned
            | DataType::UnsignedInteger
            | DataType::Float4
            | DataType::Float32
            | DataType::Float64
            | DataType::Real
            | DataType::RealUnsigned
            | DataType::Float8
            | DataType::Double(_)
            | DataType::DoubleUnsigned(_)
            | DataType::DoublePrecision
            | DataType::DoublePrecisionUnsigned
            | DataType::Bool
            | DataType::Boolean
            | DataType::Date
            | DataType::Date32
            | DataType::Time(..)
            | DataType::Datetime(_)
            | DataType::Datetime64(..)
            | DataType::Timestamp(..)
            | DataType::TimestampNtz(_)
            | DataType::JSON
            | DataType::JSONB
            | DataType::Regclass
            | DataType::Text
            | DataType::TinyText
            | DataType::MediumText
            | DataType::LongText
            | DataType::String(_)
            | DataType::FixedString(_)
            | DataType::Bytea
            | DataType::Bit(_)
            | DataType::BitVarying(_)
            | DataType::VarBit(_)
            | DataType::Enum(..)
            | DataType::Set(_)
            | DataType::GeometricType(_)
            | DataType::TsVector
            | DataType::TsQuery => SqlType::Scalar(scalar(dt, dialect)),
        }
    }

    pub(crate) fn parse(sql_type: &str) -> SqlType {
        if sql_type == "ARRAY" {
            return SqlType::Array {
                element: None,
                size: None,
            };
        }
        if let Some(inner) = sql_type.strip_prefix("ARRAY<") {
            let close = inner.rfind('>').unwrap_or(inner.len());
            let size = inner[close..]
                .strip_prefix(">[")
                .and_then(|rest| rest.strip_suffix(']'))
                .and_then(|n| n.parse().ok());
            return SqlType::Array {
                element: Some(Box::new(SqlType::parse(&inner[..close]))),
                size,
            };
        }
        if sql_type == "INTERVAL" {
            return SqlType::Interval;
        }
        let fields = |prefix: &str| {
            let inner = sql_type.strip_prefix(prefix)?.strip_suffix(')')?;
            Some(
                split_top_level(inner)
                    .into_iter()
                    .map(|field| match field.split_once(' ') {
                        Some((name, ty)) => (Some(name.to_string()), SqlType::parse(ty.trim())),
                        None => (None, SqlType::parse(field)),
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let named = |fields: Vec<(Option<String>, SqlType)>| -> Vec<(String, SqlType)> {
            fields
                .into_iter()
                .enumerate()
                .map(|(i, (name, ty))| (name.unwrap_or_else(|| format!("f{}", i + 1)), ty))
                .collect()
        };
        if let Some(fields) = fields("ROW(") {
            return SqlType::Row(fields);
        }
        if let Some(fields) = fields("STRUCT(") {
            return SqlType::Struct(named(fields));
        }
        if let Some(fields) = fields("UNION(") {
            return SqlType::Union(named(fields));
        }
        if let Some(inner) = sql_type
            .strip_prefix("MAP(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let [key, value] = split_top_level(inner).as_slice() {
                return SqlType::Map(
                    Box::new(SqlType::parse(key)),
                    Box::new(SqlType::parse(value)),
                );
            }
        }
        SqlType::Scalar(sql_type.to_string())
    }

    pub(crate) fn python(&self, dialect: SqlDialect) -> Option<String> {
        let any = |ty: &SqlType| ty.python(dialect).unwrap_or_else(|| ANY.to_string());
        match self {
            SqlType::Array {
                element,
                size: Some(_),
            } if dialect == SqlDialect::Other("duckdb") => Some(format!(
                "tuple[{}, ...]",
                element.as_deref().map_or_else(|| ANY.to_string(), any)
            )),
            SqlType::Array { element, .. } => {
                Some(match element.as_deref().and_then(|e| e.python(dialect)) {
                    Some(item) => format!("list[{item}]"),
                    None => "list".to_string(),
                })
            }
            SqlType::Row(fields) if fields.is_empty() => None,
            SqlType::Struct(fields) | SqlType::Union(fields) if fields.is_empty() => None,
            SqlType::Row(fields) => Some(format!(
                "tuple[{}]",
                fields
                    .iter()
                    .map(|(_, ty)| any(ty))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            SqlType::Struct(fields) => Some(format!(
                "dict[str, {}]",
                union(fields.iter().map(|(_, ty)| any(ty)))
            )),
            SqlType::Map(key, value) => {
                Some(format!("dict[{}, {}]", key.python(dialect)?, any(value)))
            }
            SqlType::Union(fields) => {
                let members: Option<Vec<String>> =
                    fields.iter().map(|(_, ty)| ty.python(dialect)).collect();
                Some(union(members?))
            }
            SqlType::Interval => Some("datetime.timedelta".to_string()),
            SqlType::Scalar(name) | SqlType::Unmapped(name) => scalar_python(name, dialect),
        }
    }
}

impl fmt::Display for SqlType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fields =
            |f: &mut fmt::Formatter<'_>,
             fields: &mut dyn Iterator<Item = (Option<&str>, &SqlType)>| {
                for (i, (name, ty)) in fields.enumerate() {
                    let comma = if i == 0 { "" } else { ", " };
                    match name {
                        Some(name) => write!(f, "{comma}{name} {ty}")?,
                        None => write!(f, "{comma}{ty}")?,
                    }
                }
                write!(f, ")")
            };
        match self {
            SqlType::Scalar(text) | SqlType::Unmapped(text) => write!(f, "{text}"),
            SqlType::Array { element: None, .. } => write!(f, "ARRAY"),
            SqlType::Array {
                element: Some(element),
                size,
            } => match size {
                Some(size) => write!(f, "ARRAY<{element}>[{size}]"),
                None => write!(f, "ARRAY<{element}>"),
            },
            SqlType::Row(row) => {
                write!(f, "ROW(")?;
                fields(f, &mut row.iter().map(|(name, ty)| (name.as_deref(), ty)))
            }
            SqlType::Struct(row) => {
                write!(f, "STRUCT(")?;
                fields(
                    f,
                    &mut row.iter().map(|(name, ty)| (Some(name.as_str()), ty)),
                )
            }
            SqlType::Union(row) => {
                write!(f, "UNION(")?;
                fields(
                    f,
                    &mut row.iter().map(|(name, ty)| (Some(name.as_str()), ty)),
                )
            }
            SqlType::Map(key, value) => write!(f, "MAP({key}, {value})"),
            SqlType::Interval => write!(f, "INTERVAL"),
        }
    }
}

fn custom(name: &str, args: &[String], dialect: SqlDialect) -> Option<SqlType> {
    let ty = |text: &str| -> Option<SqlType> {
        let parsed = Parser::new(dialect.parser_dialect().as_ref())
            .try_with_sql(text)
            .ok()?
            .parse_data_type()
            .ok()?;
        Some(SqlType::of(&parsed, dialect))
    };
    let pairs = || -> Option<Vec<(String, SqlType)>> {
        (!args.is_empty() && args.len().is_multiple_of(2)).then(|| {
            args.chunks(2)
                .map(|pair| Some((pair[0].clone(), ty(&pair[1])?)))
                .collect()
        })?
    };
    match name {
        "ROW" => Some(SqlType::Row(
            pairs()?
                .into_iter()
                .map(|(name, ty)| (Some(name), ty))
                .collect(),
        )),
        "STRUCT" => Some(SqlType::Struct(pairs()?)),
        "UNION" => Some(SqlType::Union(pairs()?)),
        "MAP" => match args {
            [key, value] => Some(SqlType::Map(Box::new(ty(key)?), Box::new(ty(value)?))),
            _ => None,
        },
        _ => None,
    }
}

fn field_name(field: &StructField, index: usize) -> String {
    field
        .field_name
        .as_ref()
        .map_or_else(|| format!("f{}", index + 1), |name| name.value.clone())
}

fn union(parts: impl IntoIterator<Item = String>) -> String {
    let mut members: Vec<String> = Vec::new();
    for part in parts {
        for member in top_level_members(&part) {
            if !members.iter().any(|m| m == member) {
                members.push(member.to_string());
            }
        }
    }
    members.join(" | ")
}

fn top_level_members(union: &str) -> Vec<&str> {
    let mut members = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in union.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '|' if depth == 0 => {
                members.push(union[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    members.push(union[start..].trim());
    members
}

fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in text.char_indices() {
        match c {
            '(' | '<' => depth += 1,
            ')' | '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts
}

static SQL_TO_PYTHON_TYPE: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    HashMap::from([
        ("INT", "int"),
        ("INTEGER", "int"),
        ("BIGINT", "int"),
        ("SMALLINT", "int"),
        ("TINYINT", "int"),
        ("MEDIUMINT", "int"),
        ("YEAR", "int"),
        ("SIGNED", "int"),
        ("UNSIGNED", "int"),
        ("UTINYINT", "int"),
        ("USMALLINT", "int"),
        ("UMEDIUMINT", "int"),
        ("UINT", "int"),
        ("UBIGINT", "int"),
        ("INT128", "int"),
        ("UINT128", "int"),
        ("INT256", "int"),
        ("UINT256", "int"),
        ("FLOAT", "float"),
        ("DOUBLE", "float"),
        ("REAL", "float"),
        ("UDOUBLE", "float"),
        ("TEXT", "str"),
        ("VARCHAR", "str"),
        ("CHAR", "str"),
        ("STRING", "str"),
        ("NAME", "str"),
        ("ENUM", "str"),
        ("CITEXT", "str"),
        ("HSTORE", "dict[str, str | None]"),
        ("LTREE", "str"),
        ("LQUERY", "str"),
        ("LTXTQUERY", "str"),
        ("QUERY_INT", "str"),
        ("VECTOR", "str"),
        ("HALFVEC", "str"),
        ("SPARSEVEC", "str"),
        ("GEOMETRY", "str"),
        ("GEOGRAPHY", "str"),
        ("BOX2D", "str"),
        ("BOX3D", "str"),
        ("BPCHAR", "str"),
        ("XML", "str"),
        ("MONEY", "str"),
        ("TSVECTOR", "str"),
        ("TSQUERY", "str"),
        ("MACADDR", "str"),
        ("MACADDR8", "str"),
        ("PG_NODE_TREE", "str"),
        ("ACLITEM", "str"),
        ("\"CHAR\"", "str"),
        ("OID", "int"),
        ("XID", "str"),
        ("XID8", "str"),
        ("PG_LSN", "str"),
        ("PG_SNAPSHOT", "str"),
        ("TXID_SNAPSHOT", "str"),
        ("CID", "str"),
        ("REGPROC", "str"),
        ("REGPROCEDURE", "str"),
        ("REGOPER", "str"),
        ("REGOPERATOR", "str"),
        ("REGCLASS", "str"),
        ("REGTYPE", "str"),
        ("REGCONFIG", "str"),
        ("REGDICTIONARY", "str"),
        ("REGNAMESPACE", "str"),
        ("REGROLE", "str"),
        ("REGCOLLATION", "str"),
        ("TID", "str"),
        ("ANYARRAY", "str"),
        ("INT2VECTOR", "str"),
        ("OIDVECTOR", "str"),
        ("SERIAL", "int"),
        ("SMALLSERIAL", "int"),
        ("BIGSERIAL", "int"),
        ("INET", INET),
        ("CIDR", CIDR),
        ("BOOLEAN", "bool"),
        ("BOOL", "bool"),
        ("DATE", "datetime.date"),
        ("TIMESTAMP", "datetime.datetime"),
        ("TIMESTAMPTZ", "datetime.datetime"),
        ("DATETIME", "datetime.datetime"),
        ("TIME", "datetime.time"),
        ("TIMETZ", "datetime.time"),
        ("INTERVAL", "datetime.timedelta"),
        ("JSON", ANY),
        ("JSONB", ANY),
        ("RECORD", "tuple[typing.Any, ...]"),
        ("UUID", "uuid.UUID"),
        ("BYTEA", "bytes"),
        ("BLOB", "bytes"),
        ("BINARY", "bytes"),
        ("VARBINARY", "bytes"),
    ])
});

#[expect(clippy::too_many_lines, reason = "split it, never grow it")]
fn scalar(dt: &DataType, dialect: SqlDialect) -> String {
    let common = match dt {
        DataType::Integer(None) | DataType::Int(None) | DataType::Int4(None) => Some("INT"),
        DataType::BigInt(None) => Some("BIGINT"),
        DataType::SmallInt(None) => Some("SMALLINT"),
        DataType::Text => Some("TEXT"),
        DataType::Boolean => Some("BOOLEAN"),
        DataType::Uuid => Some("UUID"),
        DataType::Date => Some("DATE"),
        DataType::Bytea => Some("VARBINARY"),
        DataType::JSON => Some("JSON"),
        DataType::JSONB => Some("JSONB"),
        DataType::Real if dialect != SqlDialect::MySql => Some("FLOAT"),
        DataType::DoublePrecision => Some("DOUBLE"),
        DataType::Varchar(None) => Some("VARCHAR"),
        DataType::Char(None) => Some("CHAR"),
        _ => None,
    };
    if let Some(common) = common {
        return common.to_string();
    }
    let labels = |labels: &mut dyn Iterator<Item = &String>| {
        let quoted: Vec<String> = labels
            .map(|label| format!("'{}'", label.replace('\'', "''")))
            .collect();
        quoted.join(", ")
    };
    match dt {
        DataType::Enum(members, _) => {
            let mut names = members.iter().map(|member| match member {
                sqlparser::ast::EnumMember::Name(name)
                | sqlparser::ast::EnumMember::NamedValue(name, _) => name,
            });
            return format!("ENUM({})", labels(&mut names));
        }
        DataType::Set(members) => return format!("SET({})", labels(&mut members.iter())),
        _ => {}
    }
    let text = dt.to_string().to_uppercase();
    let (name, args) = match (text.find('('), text.find(')')) {
        (Some(open), Some(close)) if open < close => {
            let args: Vec<&str> = text[open + 1..close].split(',').map(str::trim).collect();
            (
                format!("{} {}", &text[..open], &text[close + 1..]),
                format!("({})", args.join(", ")),
            )
        }
        _ => (text.clone(), String::new()),
    };
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let (name, unsigned) = match name.strip_suffix(" UNSIGNED") {
        Some(name) => (name, true),
        None => (name.as_str(), false),
    };
    let mysql = dialect == SqlDialect::MySql;
    let postgres = dialect == SqlDialect::Postgres;
    if postgres && name == "FLOAT" {
        let bits: Option<u32> = args.trim_matches(['(', ')']).parse().ok();
        return if bits.is_some_and(|bits| bits <= 24) {
            "FLOAT"
        } else {
            "DOUBLE"
        }
        .to_string();
    }
    let base = match name {
        "REAL" if mysql => "DOUBLE",
        "BLOB" if mysql => "BLOB",
        "TIMESTAMP WITH TIME ZONE" => "TIMESTAMPTZ",
        "TIME WITH TIME ZONE" => "TIMETZ",
        "TIMESTAMP WITHOUT TIME ZONE" => "TIMESTAMP",
        "TIME WITHOUT TIME ZONE" => "TIME",
        "INTEGER" | "INT4" => "INT",
        "INT1" => "TINYINT",
        "INT2" | "INT16" => "SMALLINT",
        "INT32" => "INT",
        "INT8" if dialect == SqlDialect::ClickHouse => "TINYINT",
        "INT8" | "INT64" => "BIGINT",
        "UINT8" => "UTINYINT",
        "UINT16" => "USMALLINT",
        "UINT32" => "UINT",
        "UINT64" => "UBIGINT",
        "HUGEINT" => "INT128",
        "UHUGEINT" => "UINT128",
        "FLOAT32" => "FLOAT",
        "FLOAT64" => "DOUBLE",
        "NUMBER" => "DECIMAL",
        "BIGNUMERIC" => "BIGDECIMAL",
        "VARCHAR2" | "NVARCHAR2" => "VARCHAR",
        "CLOB" => "TEXT",
        "BYTES" => "BINARY",
        "UNIQUEIDENTIFIER" => "UUID",
        "TIMESTAMP_NTZ" | "DATETIME2" => "TIMESTAMP",
        "TIMESTAMP_TZ" | "TIMESTAMP_LTZ" | "DATETIMEOFFSET" => "TIMESTAMPTZ",
        "FLOAT8" | "DOUBLE PRECISION" => "DOUBLE",
        "FLOAT4" | "REAL" => "FLOAT",
        "NUMERIC" | "DEC" | "FIXED" => "DECIMAL",
        "CHARACTER VARYING" | "NVARCHAR" => "VARCHAR",
        "CHARACTER LARGE OBJECT" | "CHAR LARGE OBJECT" => "TEXT",
        "BIT VARYING" => "VARBIT",
        "CHARACTER" | "NCHAR" => "CHAR",
        "TINYTEXT" | "MEDIUMTEXT" | "LONGTEXT" => "TEXT",
        "TINYBLOB" | "MEDIUMBLOB" | "LONGBLOB" => "BLOB",
        "STRING" => "TEXT",
        "BOOL" => "BOOLEAN",
        "BYTEA" | "BLOB" => "VARBINARY",
        other => other,
    };
    let base = match (mysql, base) {
        (true, "TIMESTAMP") => "TIMESTAMPTZ",
        (true, "INT3" | "MIDDLEINT") => "MEDIUMINT",
        (true, "SIGNED" | "SIGNED INTEGER") => "BIGINT",
        (true, "UNSIGNED" | "UNSIGNED INTEGER") => "UBIGINT",
        _ if unsigned && base == "FLOAT" => "DOUBLE",
        _ => base,
    };
    let sign = if unsigned { "U" } else { "" };
    format!("{sign}{base}{args}")
}

/// Every Python type a SQL type maps to, one union member at a time (`int`,
/// `ipaddress.IPv4Address`, ...), a generic type whole: what the row-type checks must know.
pub fn python_types() -> std::collections::BTreeSet<&'static str> {
    SQL_TO_PYTHON_TYPE
        .values()
        .flat_map(|python| {
            if python.contains('[') {
                vec![*python]
            } else {
                python.split(" | ").collect()
            }
        })
        .chain([DECIMAL, "float", "datetime.timedelta", "bytes", "str", ANY])
        .collect()
}

pub(super) fn decimal_type(dialect: SqlDialect) -> &'static str {
    match dialect {
        SqlDialect::Sqlite | SqlDialect::Other("oracle") => "float",
        _ => DECIMAL,
    }
}

const POSTGRES_EXTENSION_TYPES: [&str; 12] = [
    "HSTORE",
    "LTREE",
    "LQUERY",
    "LTXTQUERY",
    "QUERY_INT",
    "VECTOR",
    "HALFVEC",
    "SPARSEVEC",
    "GEOMETRY",
    "GEOGRAPHY",
    "BOX2D",
    "BOX3D",
];

fn scalar_python(sql_type: &str, dialect: SqlDialect) -> Option<String> {
    let base = sql_type.split(['(', '<']).next().unwrap_or_default().trim();
    match base {
        "DECIMAL" | "UDECIMAL" | "BIGDECIMAL" | "DECFLOAT" => {
            Some(decimal_type(dialect).to_string())
        }
        "DATE" | "TIME" | "TIMETZ" | "TIMESTAMP" | "TIMESTAMPTZ" | "DATETIME"
            if dialect == SqlDialect::Sqlite =>
        {
            Some("str".to_string())
        }
        "BOOLEAN" | "BOOL" if dialect == SqlDialect::Sqlite => Some("int".to_string()),
        "TIME" if dialect == SqlDialect::MySql => Some("datetime.timedelta".to_string()),
        "BIT" | "VARBIT" if dialect == SqlDialect::MySql => Some("bytes".to_string()),
        "SET" if dialect == SqlDialect::MySql => Some("str".to_string()),
        "GEOMETRY" | "POINT" | "LINESTRING" | "POLYGON" | "MULTIPOINT" | "MULTILINESTRING"
        | "MULTIPOLYGON" | "GEOMETRYCOLLECTION"
            if dialect == SqlDialect::MySql =>
        {
            Some("bytes".to_string())
        }
        "POINT" | "LINE" | "LSEG" | "BOX" | "PATH" | "POLYGON" | "CIRCLE"
            if dialect == SqlDialect::Postgres =>
        {
            Some("str".to_string())
        }
        "UUID" if dialect == SqlDialect::Sqlite => Some("str".to_string()),
        "BIT" | "VARBIT" => Some("str".to_string()),
        _ => SQL_TO_PYTHON_TYPE
            .get(base)
            .filter(|_| {
                dialect == SqlDialect::Postgres || !POSTGRES_EXTENSION_TYPES.contains(&base)
            })
            .map(ToString::to_string)
            .or_else(|| (dialect == SqlDialect::Sqlite).then(|| sqlite_affinity(base))?),
    }
}

fn sqlite_affinity(name: &str) -> Option<String> {
    let name = name.to_ascii_uppercase();
    let has = |part: &str| name.contains(part);
    Some(
        if name.is_empty() || name == "ANY" {
            return None;
        } else if has("INT") {
            "int"
        } else if has("CHAR") || has("CLOB") || has("TEXT") {
            "str"
        } else if has("BLOB") {
            "bytes"
        } else if has("REAL") || has("FLOA") || has("DOUB") {
            "float"
        } else {
            decimal_type(SqlDialect::Sqlite)
        }
        .to_string(),
    )
}

pub(crate) fn mapped(sql: &str, dialect: SqlDialect) -> (Option<Rc<str>>, Rc<str>) {
    type Mapped = FxHashMap<Rc<str>, Option<Rc<str>>>;
    thread_local! {
        static MAPPED: RefCell<Vec<(SqlDialect, Mapped)>> = const { RefCell::new(Vec::new()) };
    }
    MAPPED.with_borrow_mut(|mapped| {
        let at = match mapped.iter().position(|(seen, _)| *seen == dialect) {
            Some(at) => at,
            None => {
                mapped.push((dialect, Mapped::default()));
                mapped.len() - 1
            }
        };
        let types = &mut mapped[at].1;
        if let Some((sql, python)) = types.get_key_value(sql) {
            return (python.clone(), Rc::clone(sql));
        }
        if types.len() >= 4096 {
            types.clear();
        }
        let python: Option<Rc<str>> = python_type(sql, dialect).map(Rc::from);
        let sql: Rc<str> = Rc::from(sql);
        types.insert(Rc::clone(&sql), python.clone());
        (python, sql)
    })
}

pub(crate) fn typed(
    sql_type: String,
    python_type: Option<String>,
    dialect: SqlDialect,
) -> (Option<String>, Option<String>) {
    match python_type {
        Some(python_type) => (Some(python_type), Some(sql_type)),
        None => {
            let (python, sql) = mapped(&sql_type, dialect);
            (python.map(|ty| ty.to_string()), Some(sql.to_string()))
        }
    }
}

pub(super) fn array_element(sql_type: &str) -> Option<&str> {
    let inner = sql_type.strip_prefix("ARRAY<")?;
    Some(&inner[..inner.rfind('>')?])
}

pub(super) fn type_base(sql_type: &str) -> &str {
    sql_type.split(['(', '<']).next().unwrap_or_default().trim()
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod scalar_python_types {
    use super::*;

    const DIALECTS: [SqlDialect; 7] = [
        SqlDialect::Postgres,
        SqlDialect::MySql,
        SqlDialect::Sqlite,
        SqlDialect::ClickHouse,
        SqlDialect::Other("duckdb"),
        SqlDialect::Other("oracle"),
        SqlDialect::Other("generic"),
    ];

    const MATCHED: [&str; 30] = [
        "DECIMAL",
        "UDECIMAL",
        "BIGDECIMAL",
        "DECFLOAT",
        "DATE",
        "TIME",
        "TIMETZ",
        "TIMESTAMP",
        "TIMESTAMPTZ",
        "DATETIME",
        "BOOLEAN",
        "BOOL",
        "BIT",
        "VARBIT",
        "SET",
        "GEOMETRY",
        "POINT",
        "LINESTRING",
        "POLYGON",
        "MULTIPOINT",
        "MULTILINESTRING",
        "MULTIPOLYGON",
        "GEOMETRYCOLLECTION",
        "LINE",
        "LSEG",
        "BOX",
        "PATH",
        "CIRCLE",
        "UUID",
        "JSON",
    ];

    const STDLIB: [&str; 18] = [
        "int",
        "float",
        "str",
        "bytes",
        "bool",
        "decimal.Decimal",
        "datetime.date",
        "datetime.time",
        "datetime.datetime",
        "datetime.timedelta",
        "uuid.UUID",
        "ipaddress.IPv4Address",
        "ipaddress.IPv6Address",
        "ipaddress.IPv4Interface",
        "ipaddress.IPv6Interface",
        "ipaddress.IPv4Network",
        "ipaddress.IPv6Network",
        "typing.Any",
    ];

    fn well_formed(python: &str) -> bool {
        let members = top_level_members(python);
        if members.len() > 1 {
            let distinct: std::collections::BTreeSet<_> = members.iter().collect();
            return distinct.len() == members.len()
                && members.iter().all(|m| *m == "None" || well_formed(m));
        }
        if let Some((key, value)) = python
            .strip_prefix("dict[")
            .and_then(|rest| rest.strip_suffix(']'))
            .and_then(|pair| pair.split_once(", "))
        {
            return well_formed(key) && well_formed(value);
        }
        python
            .strip_prefix("tuple[")
            .and_then(|rest| rest.strip_suffix(", ...]"))
            .map_or_else(|| STDLIB.contains(&python), well_formed)
    }

    fn names() -> impl Iterator<Item = &'static str> {
        SQL_TO_PYTHON_TYPE
            .keys()
            .copied()
            .chain(MATCHED)
            .chain(UNMAPPED_BUILTINS)
    }

    #[test]
    fn every_scalar_type_is_well_formed() {
        for dialect in DIALECTS {
            for name in names() {
                if let Some(python) = scalar_python(name, dialect) {
                    assert!(well_formed(&python), "{dialect:?} {name}: {python}");
                }
            }
        }
        let python = |dialect, name| scalar_python(name, dialect).unwrap_or_default();
        for dialect in DIALECTS {
            for name in [
                "SMALLINT",
                "INT",
                "BIGINT",
                "TINYINT",
                "MEDIUMINT",
                "SERIAL",
                "BIGSERIAL",
                "UBIGINT",
                "INT128",
                "UINT256",
            ] {
                assert_eq!(python(dialect, name), "int", "{dialect:?} {name}");
            }
            let decimal = match dialect {
                SqlDialect::Sqlite | SqlDialect::Other("oracle") => "float",
                _ => DECIMAL,
            };
            for name in ["DECIMAL", "UDECIMAL", "BIGDECIMAL", "DECFLOAT"] {
                assert_eq!(python(dialect, name), decimal, "{dialect:?} {name}");
            }
            if dialect != SqlDialect::Sqlite {
                assert_eq!(python(dialect, "DATE"), "datetime.date");
                assert_eq!(python(dialect, "TIMESTAMP"), "datetime.datetime");
                assert_eq!(python(dialect, "TIMESTAMPTZ"), "datetime.datetime");
            }
            assert_eq!(
                SqlType::Interval.python(dialect).as_deref(),
                Some("datetime.timedelta")
            );
        }
        for name in ["DATE", "TIME", "TIMESTAMP", "DATETIME"] {
            assert_eq!(python(SqlDialect::Sqlite, name), "str");
        }
        assert_eq!(python(SqlDialect::MySql, "TIME"), "datetime.timedelta");
    }
}
