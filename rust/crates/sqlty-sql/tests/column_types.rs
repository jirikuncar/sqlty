//! What a host reads from a column's SQL type.

use sqlty_sql::analyzer::{self, ColumnType, SqlDialect};

#[test]
fn drivers_load_types_of_one_kind_alike() {
    const ANY: [(&str, &[&str]); 25] = [
        ("bool", &["BOOLEAN"]),
        ("int8", &["TINYINT", "TINYINT(1)"]),
        ("int16", &["SMALLINT", "SMALLSERIAL", "YEAR"]),
        ("int24", &["MEDIUMINT"]),
        ("int32", &["INT", "SERIAL"]),
        ("int64", &["BIGINT", "BIGSERIAL", "UNSIGNED_BIG_INT"]),
        ("uint8", &["UTINYINT"]),
        ("uint16", &["USMALLINT"]),
        ("uint24", &["UMEDIUMINT"]),
        ("uint32", &["UINT"]),
        ("uint64", &["UBIGINT"]),
        ("oid", &["OID"]),
        ("geometry", &["GEOMETRY", "POINT", "MULTIPOLYGON"]),
        ("float32", &["FLOAT", "UFLOAT"]),
        ("float64", &["DOUBLE", "UDOUBLE"]),
        ("decimal", &["DECIMAL", "DECIMAL(10, 2)"]),
        ("text", &["VARCHAR(9)", "TEXT", "NAME", "ENUM('a', 'b')"]),
        ("bytes", &["BINARY(4)", "VARBINARY", "BLOB"]),
        ("json", &["JSON", "JSONB"]),
        ("date", &["DATE"]),
        ("time", &["TIME"]),
        ("timestamp", &["DATETIME", "TIMESTAMP", "TIMESTAMPTZ"]),
        ("uuid", &["UUID"]),
        ("interval", &["INTERVAL"]),
        ("network", &["INET", "CIDR"]),
    ];
    for (kind, names) in ANY {
        for name in names {
            let found = ColumnType::new(name).kind(Some(SqlDialect::POSTGRES));
            assert_eq!(found, Some(kind), "{name}");
        }
    }
    assert_eq!(ColumnType::new("MACADDR").kind(None), Some("macaddr"));
    assert_eq!(ColumnType::new("MOOD").kind(None), None);
}

#[test]
fn a_dialect_changes_the_kind_of_some_types() {
    for (dialect, name, kind) in [
        (SqlDialect::MYSQL, "TINYINT(1)", Some("bool")),
        (SqlDialect::MYSQL, "TINYINT(4)", Some("int8")),
        (SqlDialect::MYSQL, "BIT(3)", Some("bytes")),
        (SqlDialect::POSTGRES, "BIT(3)", None),
        (SqlDialect::MARIADB, "UUID", Some("text")),
        (SqlDialect::MARIADB, "VECTOR(3)", Some("bytes")),
        (SqlDialect::MYSQL, "VECTOR(3)", None),
        (SqlDialect::Sqlite, "JSONB", Some("bytes")),
    ] {
        let found = ColumnType::new(name).kind(Some(dialect));
        assert_eq!(found, kind, "{name} {dialect:?}");
    }
}

#[test]
fn an_array_gives_its_elements() {
    let array = ColumnType::new("ARRAY<ARRAY<VARCHAR(9)>>");
    assert_eq!(
        array.element().map(ColumnType::text),
        Some("ARRAY<VARCHAR(9)>")
    );
    assert_eq!(array.innermost().name(), "VARCHAR");
    assert_eq!(array.name(), "ARRAY<ARRAY<VARCHAR(9)>>");
    assert_eq!(ColumnType::new("INT").innermost().text(), "INT");
    assert_eq!(ColumnType::new("ARRAY<INT>[3]").innermost().text(), "INT");
}

#[test]
fn a_constant_has_the_type_of_its_value() {
    let sql = "SELECT 1 AS a, 1.5 AS b, 'x' AS c, true AS d, NULL AS e, 1e3 AS f";
    for (dialect, fraction, exponent) in [
        ("mysql", "DECIMAL", "DOUBLE"),
        ("sqlite", "DOUBLE", "DOUBLE"),
        ("postgres", "DECIMAL", "DECIMAL"),
    ] {
        let columns = analyzer::analyze_select(sql, dialect, None).unwrap();
        let types: Vec<_> = { columns.iter() }
            .map(|column| column.sql().map(ColumnType::text))
            .collect();
        let expected = [
            Some("INT"),
            Some(fraction),
            Some("TEXT"),
            Some("BOOLEAN"),
            None,
            Some(exponent),
        ];
        assert_eq!(types, expected, "{dialect}");
    }
}

#[test]
fn a_parameter_has_the_type_of_its_use() {
    let sql = "SELECT 1 WHERE $1 = 3000000000 AND $2 IS NULL";
    let params = analyzer::analyze_params(sql, "postgres", None).unwrap();
    let types: Vec<_> = { params.iter() }
        .map(|param| param.sql().map(ColumnType::text))
        .collect();
    assert_eq!(types, [Some("BIGINT"), None]);
}
