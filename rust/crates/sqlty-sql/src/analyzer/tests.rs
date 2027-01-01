use super::kind::Kind;
use super::preprocess::{parse_query, PARSES};
use super::*;
use sqlty_drivers::{baseline, Language};

#[test]
fn test_a_query_is_parsed_once() {
    for (sql, dialect) in [
        ("SELECT 1", SqlDialect::POSTGRES),
        (
            "SELECT %s, 'TABLE t' FROM t FOR NO KEY UPDATE",
            SqlDialect::POSTGRES,
        ),
        ("SELECT 7 MOD 3", SqlDialect::MYSQL),
        (
            "SELECT a FROM t WHERE a BETWEEN SYMMETRIC 1 AND 2",
            SqlDialect::POSTGRES,
        ),
    ] {
        PARSES.with(|n| n.set(0));
        assert!(parse_query(sql, dialect).is_some(), "{sql}");
        assert_eq!(PARSES.with(std::cell::Cell::get), 1, "{sql}");
    }
}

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
