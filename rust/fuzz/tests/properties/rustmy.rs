//! Random MySQL schemas, rows and queries, with `SQLTY_MYSQL_DSN`: each value rustmy returns
//! has the Python type sqlty infers for its column, NULL only where that type allows it.

use proptest::prelude::*;

use crate::draw::{check, Draw};
use crate::engine;

/// Column types, and a value of each.
#[rustfmt::skip]
const TYPES: [(&str, &str); 26] = [
    ("TINYINT", "1"), ("SMALLINT", "2"), ("MEDIUMINT", "-3"), ("INT", "3"),
    ("INT UNSIGNED", "7"), ("BIGINT", "-4"), ("BIGINT UNSIGNED", "4"), ("BOOLEAN", "TRUE"),
    ("DECIMAL(10, 2)", "4.5"), ("FLOAT", "1.5"), ("DOUBLE", "2.5"), ("BIT(8)", "5"),
    ("CHAR(3)", "'abc'"), ("VARCHAR(10)", "'y'"), ("TEXT", "'x'"), ("BLOB", "x'00ff'"),
    ("DATE", "'2024-01-02'"), ("TIME", "'10:00:00'"), ("DATETIME", "'2024-01-02 10:00:00'"),
    ("DATETIME(6)", "'2024-01-02 10:00:00.5'"), ("TIMESTAMP", "'2024-01-02 10:00:00'"),
    ("YEAR", "2024"), ("JSON", "'{\"a\": 1}'"), ("ENUM('a', 'b')", "'a'"),
    ("SET('a', 'b')", "'a,b'"), ("VARBINARY(4)", "x'01'"),
];
const NUMERIC: [&str; 11] = [
    "TINYINT",
    "SMALLINT",
    "MEDIUMINT",
    "INT",
    "INT UNSIGNED",
    "BIGINT",
    "BIGINT UNSIGNED",
    "DECIMAL(10, 2)",
    "FLOAT",
    "DOUBLE",
    "YEAR",
];
const TEXT: [&str; 3] = ["CHAR(3)", "VARCHAR(10)", "TEXT"];
const TEMPORAL: [&str; 4] = ["DATE", "DATETIME", "DATETIME(6)", "TIMESTAMP"];

fn value(kind: &str) -> &'static str {
    TYPES
        .iter()
        .find(|(name, _)| *name == kind)
        .map_or("NULL", |(_, value)| value)
}

fn expression(d: &mut Draw<'_>, (column, kind): &(String, &str), aggregate: bool) -> String {
    let mut choices = if aggregate {
        vec!["count", "count_star", "max", "min", "group_concat"]
    } else {
        vec![
            "column",
            "cast_char",
            "coalesce",
            "ifnull",
            "is_null",
            "case",
            "if",
        ]
    };
    match aggregate {
        false if NUMERIC.contains(kind) => {
            choices.extend(["plus", "times", "divide", "div", "abs", "cast_signed"]);
        }
        false if TEXT.contains(kind) => choices.extend(["lower", "concat", "length"]),
        false if TEMPORAL.contains(kind) => choices.extend(["year", "date_add", "date"]),
        true if NUMERIC.contains(kind) => choices.extend(["sum", "avg"]),
        _ => {}
    }
    match d.pick(&choices) {
        "column" => column.clone(),
        "cast_char" => format!("CAST({column} AS CHAR)"),
        "cast_signed" => format!("CAST({column} AS SIGNED)"),
        "coalesce" => format!("COALESCE({column}, {})", value(kind)),
        "ifnull" => format!("IFNULL({column}, {})", value(kind)),
        "is_null" => format!("{column} IS NULL"),
        "case" => format!("CASE WHEN {column} IS NOT NULL THEN {column} END"),
        "if" => format!("IF({column} IS NULL, NULL, {column})"),
        "plus" => format!("{column} + 1"),
        "times" => format!("{column} * 2"),
        "divide" => format!("{column} / 2"),
        "div" => format!("{column} DIV 2"),
        "concat" => format!("CONCAT({column}, 'x')"),
        "date_add" => format!("DATE_ADD({column}, INTERVAL 1 DAY)"),
        "count_star" => "COUNT(*)".into(),
        function => format!("{}({column})", function.to_uppercase()),
    }
}

#[derive(Debug)]
struct Case {
    schema: String,
    rows: Vec<String>,
    query: String,
}

fn cases(d: &mut Draw<'_>) -> Case {
    let tables: Vec<Vec<(&str, bool)>> = (0..d.int(1, 2))
        .map(|_| {
            (0..d.int(1, 4))
                .map(|_| (d.pick(&TYPES).0, d.bool()))
                .collect()
        })
        .collect();
    let mut schema = String::new();
    let mut rows = Vec::new();
    for (i, columns) in tables.iter().enumerate() {
        let ddl: Vec<String> = columns
            .iter()
            .enumerate()
            .map(|(j, (kind, not_null))| {
                format!("c{j} {kind}{}", if *not_null { " NOT NULL" } else { "" })
            })
            .collect();
        schema += &format!(
            "CREATE TABLE t{i} (id INT PRIMARY KEY, {});\n",
            ddl.join(", ")
        );
        for id in 0..d.int(0, 2) {
            let values: Vec<&str> = columns
                .iter()
                .map(|(kind, not_null)| {
                    if *not_null || d.bool() {
                        value(kind)
                    } else {
                        "NULL"
                    }
                })
                .collect();
            rows.push(format!(
                "INSERT INTO t{i} VALUES ({id}, {})",
                values.join(", ")
            ));
        }
    }
    let mut from = "t0 a".to_string();
    if tables.len() > 1 {
        from += &match d.pick(&["JOIN", "LEFT JOIN", "RIGHT JOIN", ","]) {
            "," => ", t1 b".into(),
            join => format!(" {join} t1 b ON b.id = a.id"),
        };
    }
    let columns: Vec<(String, &str)> = tables
        .iter()
        .zip(["a", "b"])
        .flat_map(|(columns, alias)| {
            columns
                .iter()
                .enumerate()
                .map(move |(j, (kind, _))| (format!("{alias}.c{j}"), *kind))
        })
        .collect();
    let aggregate = d.bool();
    let items: Vec<String> = d
        .list(1, 4, |d| {
            let column = d.pick(&columns).clone();
            expression(d, &column, aggregate)
        })
        .iter()
        .enumerate()
        .map(|(i, item)| format!("{item} AS x{i}"))
        .collect();
    Case {
        schema,
        rows,
        query: format!("SELECT {} FROM {from}", items.join(", ")),
    }
}

/// Load `schema` and `rows` into `SQLTY_MYSQL_DSN`'s database, fetch `query` through rustmy
/// and check each value against the Python type sqlty gives its column.
const FETCH: &str = r#"
import os
from contextlib import closing
from urllib.parse import parse_qs, urlparse
import rustmy
from tests._value_types import matches

def check(schema, rows, query, types):
    url = urlparse(os.environ["SQLTY_MYSQL_DSN"])
    connect = {
        "host": url.hostname or "localhost",
        "port": url.port or 3306,
        "user": url.username or "root",
        "password": url.password or "",
        "database": url.path.lstrip("/"),
        "autocommit": True,
        **{key: values[0] for key, values in parse_qs(url.query).items()},
    }
    with closing(rustmy.connect(**connect)) as conn, conn.cursor() as cursor:
        cursor.execute("DROP TABLE IF EXISTS t0, t1")
        for statement in [*schema.split(";\n"), *rows]:
            if statement.strip():
                cursor.execute(statement)
        cursor.execute(query)
        fetched = cursor.fetchall()
    # sqlty keeps `bool` for MySQL's booleans and comparisons, which drivers return as the
    # integers 0 and 1 (docs/reference/types.md).
    wrong = [
        f"{value!r} ({type(value).__name__}) is not {python_type}"
        for row in fetched
        for value, python_type in zip(row, types)
        if python_type is not None and not matches(value, python_type.replace("bool", "int"))
    ]
    assert not wrong, wrong
"#;

#[test]
fn rustmy_values_have_the_python_types() {
    if std::env::var_os("SQLTY_MYSQL_DSN").is_none() {
        return eprintln!(
            "rustmy_values_have_the_python_types: set SQLTY_MYSQL_DSN to compare with a server"
        );
    }
    if crate::python::run("import rustmy").is_err() {
        return eprintln!(
            "rustmy_values_have_the_python_types: set SQLTY_FUZZ_PYTHON to a Python with rustmy"
        );
    }
    check(cases, |case| {
        let schema = engine::schema(&case.schema, "mysql");
        let columns = engine::analyze_select(&case.query, "mysql", Some(&schema));
        prop_assert!(
            columns.is_some(),
            "{}\n{}: not analyzed",
            case.schema,
            case.query
        );
        let types: Vec<String> = columns
            .unwrap_or_default()
            .iter()
            .map(|column| {
                column
                    .display_type()
                    .map_or("None".into(), |t| crate::python::literal(&t))
            })
            .collect();
        let rows: Vec<String> = case
            .rows
            .iter()
            .map(|r| crate::python::literal(r))
            .collect();
        let checked = crate::python::run(&format!(
            "{FETCH}\ncheck({}, [{}], {}, [{}])\n",
            crate::python::literal(&case.schema),
            rows.join(", "),
            crate::python::literal(&case.query),
            types.join(", ")
        ));
        prop_assert!(
            checked.is_ok(),
            "{}{}\n{}\n{}",
            case.schema,
            case.rows.join(";\n"),
            case.query,
            checked.unwrap_err()
        );
        Ok(())
    });
}
