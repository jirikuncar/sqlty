use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use postgres::SimpleQueryMessage;
use proptest::prelude::*;
use regex::Regex;
use sqlty_sql::analyzer::{self, Column};

use crate::draw::{check, Draw};
use crate::engine;

#[rustfmt::skip]
const TYPES: [(&str, &str); 27] = [
    ("BIGINT", "2::BIGINT"), ("BOOLEAN", "TRUE"), ("BYTEA", "'\\x00'::BYTEA"),
    ("DATE", "DATE '2024-01-01'"), ("DOUBLE PRECISION", "2.5::DOUBLE PRECISION"),
    ("INTEGER", "1"), ("INTEGER[]", "ARRAY[1]"), ("INTERVAL", "INTERVAL '1 day'"),
    ("JSONB", "'{}'::JSONB"), ("NUMERIC(10, 2)", "1.5"), ("REAL", "1.5::REAL"),
    ("SMALLINT", "3::SMALLINT"), ("TEXT", "'a'"), ("TEXT[]", "ARRAY['a']"),
    ("TIMESTAMP", "TIMESTAMP '2024-01-01 00:00:00'"), ("TIMESTAMPTZ", "now()"),
    ("UUID", "gen_random_uuid()"), ("VARCHAR(20)", "'b'::VARCHAR(20)"), ("CHAR(3)", "'c'::CHAR(3)"),
    ("JSON", "'[1]'::JSON"), ("INT4RANGE", "'[1,3)'::INT4RANGE"), ("BIT(3)", "B'101'"),
    ("POINT", "POINT(1, 2)"), ("INTEGER[][]", "ARRAY[[1, 2], [3, 4]]"), ("INET", "'10.0.0.1'::INET"),
    ("TIME", "TIME '01:02:03'"), ("TSTZRANGE", "tstzrange(now(), NULL)"),
];
const NUMERIC: [&str; 6] = [
    "INTEGER",
    "BIGINT",
    "SMALLINT",
    "NUMERIC(10, 2)",
    "DOUBLE PRECISION",
    "REAL",
];
const NUMBERS: [&str; 7] = [
    "1",
    "-2147483648",
    "2147483648",
    "-9223372036854775808",
    "9223372036854775808",
    "1.5",
    "1e3",
];
const TEXT: [&str; 3] = ["TEXT", "VARCHAR(20)", "CHAR(3)"];
const TEMPORAL: [&str; 4] = ["DATE", "TIMESTAMP", "TIMESTAMPTZ", "INTERVAL"];

fn literal(kind: &str) -> &'static str {
    TYPES
        .iter()
        .find(|(name, _)| *name == kind)
        .map_or("NULL", |(_, value)| value)
}

type Table = (String, Vec<(String, &'static str, bool)>);

#[derive(Debug)]
struct Case {
    tables: Vec<Table>,
    query: String,
    items: usize,
    parameters: Vec<&'static str>,
}

fn ddl((name, columns): &Table) -> String {
    let columns: Vec<String> = columns
        .iter()
        .map(|(c, kind, not_null)| {
            format!("{c} {kind}{}", if *not_null { " NOT NULL" } else { "" })
        })
        .collect();
    let id = if name == "t1" { "BIGINT" } else { "INTEGER" };
    format!(
        "CREATE TABLE {name} (id {id} PRIMARY KEY, {});",
        columns.join(", ")
    )
}

impl Case {
    fn schema(&self) -> String {
        self.tables.iter().map(ddl).collect::<Vec<_>>().join("\n")
    }

    fn bound(&self) -> String {
        let numbered = self.parameters.iter().enumerate().rev();
        numbered.fold(self.query.clone(), |query, (at, kind)| {
            query.replace(&format!("${}", at + 1), &format!("({})", literal(kind)))
        })
    }
}

type Selected = (&'static str, String, &'static str);

fn parameter(kind: &'static str, parameters: &mut Vec<&'static str>) -> String {
    parameters.push(kind);
    format!("${}::{kind}", parameters.len())
}

fn expression(
    d: &mut Draw<'_>,
    columns: &[Selected],
    aggregate: bool,
    parameters: &mut Vec<&'static str>,
) -> String {
    let (alias, name, kind) = d.pick(columns);
    let column = format!("{alias}.{name}");
    let mut choices = if aggregate {
        vec!["count", "count_star", "sum_number"]
    } else {
        #[rustfmt::skip]
        let scalar = vec![
            "column", "cast_text", "coalesce", "is_null", "case", "number", "null", "nullif",
            "parameter", "coalesce_parameter", "one_row", "maybe_row",
        ];
        scalar
    };
    let (numeric, text) = (NUMERIC.contains(&kind), TEXT.contains(&kind));
    match aggregate {
        false if numeric => {
            choices.extend(["arith", "abs", "coalesce_number", "nullif_number"]);
            if !["DOUBLE PRECISION", "REAL"].contains(&kind) {
                choices.push("mod");
            }
        }
        false if text => choices.extend(["lower", "concat", "concat_parameter"]),
        true if numeric || text || TEMPORAL.contains(&kind) => choices.extend(["max", "min"]),
        _ => {}
    }
    if aggregate && numeric {
        choices.extend(["sum", "avg"]);
    }
    match d.pick(&choices) {
        "column" => column,
        "cast_text" => format!("{column}::TEXT"),
        "coalesce" => format!("COALESCE({column}, {})", literal(kind)),
        "is_null" => format!("{column} IS NULL"),
        "case" => format!("CASE WHEN {column} IS NOT NULL THEN {column} END"),
        "number" => d.pick(&NUMBERS).into(),
        "null" => d
            .pick(&[
                "NULL",
                "COALESCE(NULL, NULL)",
                "(SELECT NULL)",
                "CASE WHEN a.id > 1 THEN NULL END",
            ])
            .into(),
        "nullif" => d.pick(&[
            format!("NULLIF(NULL, {column})"),
            format!("NULLIF({column}, NULL)"),
        ]),
        "nullif_number" => {
            let number = d.pick(&NUMBERS);
            match d.bool() {
                true => format!("NULLIF({column}, {number})"),
                false => format!("NULLIF({number}, {column})"),
            }
        }
        "mod" => format!("mod({column}, {})", d.pick(&["1", "2147483648", "1.5"])),
        "sum_number" => format!("sum({})", d.pick(&NUMBERS)),
        "arith" => format!("{column} + {}", d.pick(&NUMBERS)),
        "coalesce_number" => format!("COALESCE({column}, {})", d.pick(&NUMBERS)),
        "concat" => format!("{column} || 'x'"),
        "parameter" => parameter(kind, parameters),
        "coalesce_parameter" => format!("COALESCE({column}, {})", parameter(kind, parameters)),
        "concat_parameter" => format!("{column} || {}", parameter(kind, parameters)),
        "one_row" => format!("(SELECT {column})"),
        "maybe_row" => format!("(SELECT {column} WHERE {column} IS NOT NULL)"),
        "count_star" => "count(*)".into(),
        function => format!("{function}({column})"),
    }
}

fn merges(from: &str) -> bool {
    from.contains("USING") || from.contains("NATURAL")
}

type Read = (&'static str, String);

fn read_column(d: &mut Draw<'_>, columns: &[Selected], from: &str) -> Read {
    let (alias, name, _) = d.pick(columns);
    let mut tables = vec!["a"];
    tables.extend(from.contains(" t1 b").then_some("b"));
    tables.extend(from.contains(" t0 c").then_some("c"));
    match d.pick(&["column", "own key", "merged key"]) {
        "own key" => {
            let table = d.pick(&tables);
            (table, format!("{table}.id"))
        }
        "merged key" if merges(from) => ("", "id".into()),
        _ => (alias, format!("{alias}.{name}")),
    }
}

fn beside_a_reused_alias((alias, column): &Read, condition: &str) -> String {
    let reused = if *alias == "a" { "b" } else { "a" };
    format!("(SELECT {column} FROM (SELECT 1 AS w) {reused}{condition})")
}

fn grouping(d: &mut Draw<'_>, keys: &[Read; 2]) -> String {
    let [(_, one), (_, other)] = keys;
    let same = one.ends_with("id") && other.ends_with("id");
    let sets = match d.pick(&["rollup", "cube", "sets", "plain", "alone"]) {
        "alone" if same => format!("ROLLUP ({one})"),
        "rollup" => format!("ROLLUP ({one}, {other})"),
        "cube" => format!("CUBE ({one}, {other})"),
        "sets" => format!("GROUPING SETS (({one}), ({other}))"),
        _ => format!("{one}, ROLLUP ({other})"),
    };
    let having = match d.bool() {
        true => format!(" HAVING count(*) > 0 AND {} IS NOT NULL", d.pick(keys).1),
        false => String::new(),
    };
    format!(" GROUP BY {sets}{having}")
}

fn cases(d: &mut Draw<'_>) -> Case {
    let tables: Vec<Table> = ["c", "d"][..d.int(1, 2)]
        .iter()
        .enumerate()
        .map(|(i, prefix)| {
            (
                format!("t{i}"),
                (0..d.int(1, 4))
                    .map(|j| (format!("{prefix}{j}"), d.pick(&TYPES).0, d.bool()))
                    .collect(),
            )
        })
        .collect();
    let mut from = format!("{} a", tables[0].0);
    if let Some((right, _)) = tables.get(1) {
        from += &match d.pick(&["JOIN", "LEFT JOIN", "RIGHT JOIN", "FULL JOIN", ","]) {
            "," => format!(", {right} b"),
            join => match d.pick(&["ON", "USING", "NATURAL"]) {
                "ON" => format!(" {join} {right} b ON b.id = a.id"),
                "USING" => format!(" {join} {right} b USING (id)"),
                natural => format!(" {natural} {join} {right} b"),
            },
        };
    }
    if merges(&from) && d.bool() {
        from += &format!(" {} t0 c USING (id)", d.pick(&["JOIN", "LEFT JOIN"]));
    }
    let mut columns: Vec<Selected> = tables
        .iter()
        .zip(["a", "b"])
        .flat_map(|((_, columns), alias)| {
            columns
                .iter()
                .map(move |(name, kind, _)| (alias, name.clone(), *kind))
        })
        .collect();
    if d.bool() {
        let (alias, name, kind) = d.pick(&columns);
        from += &format!(", LATERAL (SELECT {alias}.{name} AS v) l");
        columns.push(("l", "v".into(), kind));
    }
    let aggregate = d.bool();
    let mut parameters = Vec::new();
    let mut items = d.list(1, 4, |d| {
        expression(d, &columns, aggregate, &mut parameters)
    });
    let merges = merges(&from);
    let keys = [
        read_column(d, &columns, &from),
        read_column(d, &columns, &from),
    ];
    let grouped = aggregate && d.bool();
    if grouped {
        items.extend(keys.iter().map(|(_, key)| key.clone()));
        items.extend(keys.iter().map(|key| beside_a_reused_alias(key, "")));
    } else if !aggregate {
        items.extend(merges.then(|| "id".into()));
        items.push(beside_a_reused_alias(&keys[0], ""));
    }
    let select: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(i, item)| format!("{item} AS x{i}"))
        .collect();
    let mut query = format!("SELECT {} FROM {from}", select.join(", "));
    let key = d.pick(&keys);
    query += &match d.pick(&["", "proven", "read"]) {
        "proven" => format!(" WHERE {} IS NOT NULL", key.1),
        "read" => {
            let proven = format!(" WHERE w = 1 AND {} IS NOT NULL", key.1);
            format!(" WHERE EXISTS {}", beside_a_reused_alias(&key, &proven))
        }
        _ => String::new(),
    };
    if grouped {
        query += &grouping(d, &keys);
    }
    if d.bool() && !aggregate {
        let nulls: Vec<String> = (0..items.len())
            .map(|i| {
                if d.bool() {
                    format!("x{i}")
                } else {
                    "NULL".into()
                }
            })
            .collect();
        let nulls = format!("SELECT {} FROM ({query}) s", nulls.join(", "));
        query = d.pick(&[
            format!("{query} UNION ALL {nulls}"),
            format!("{query} UNION ALL {nulls} UNION ALL {nulls}"),
            format!("{query} UNION ALL ({nulls} UNION ALL {query})"),
        ]);
    }
    if d.bool() {
        let names: Vec<String> = (0..items.len()).map(|i| format!("x{i}")).collect();
        query = format!("WITH s AS ({query}) SELECT {} FROM s", names.join(", "));
    }
    Case {
        tables,
        query,
        items: items.len(),
        parameters,
    }
}

fn analyzed(case: &Case) -> Result<(analyzer::Schema, Vec<Column>), TestCaseError> {
    let schema = engine::schema(&case.schema(), "postgres");
    let columns = engine::analyze_select(&case.query, "postgres", Some(&schema));
    prop_assert!(columns.is_some(), "not analyzed");
    Ok((schema, columns.unwrap_or_default()))
}

#[test]
fn queries_analyze_with_one_column_per_item() {
    check(cases, |case| {
        let names: Vec<String> = analyzed(&case)?.1.into_iter().map(|c| c.name).collect();
        prop_assert_eq!(
            names,
            (0..case.items).map(|i| format!("x{i}")).collect::<Vec<_>>()
        );
        Ok(())
    });
}

#[test]
fn rewrite_and_strip_round_trip() {
    check(cases, |case| {
        let schema = engine::schema(&case.schema(), "postgres");
        let source = format!("q = \"--sql\\n{}\"\n", case.query);
        let rewritten = engine::rewrite(&source, &schema, None);
        prop_assert_eq!(&engine::strip(&rewritten, None), &source);
        prop_assert_eq!(&engine::rewrite(&rewritten, &schema, None), &rewritten);
        let found = engine::check(&rewritten, "postgres", &schema, None);
        let stale: Vec<_> = found
            .iter()
            .filter(|(rule, _)| matches!(*rule, "stale-type" | "narrow-type"))
            .collect();
        prop_assert!(stale.is_empty(), "{:?}\n{}", stale, rewritten);
        Ok(())
    });
}

#[rustfmt::skip]
const SQL_TO_PG: [(&str, &str); 29] = [
    ("SMALLINT", "int2"), ("INT", "int4"), ("INTEGER", "int4"), ("BIGINT", "int8"),
    ("DECIMAL", "numeric"), ("NUMERIC", "numeric"), ("FLOAT", "float4"), ("REAL", "float4"),
    ("DOUBLE", "float8"), ("TEXT", "text"), ("VARCHAR", "varchar"), ("CHAR", "bpchar"),
    ("BOOLEAN", "bool"), ("DATE", "date"), ("TIME", "time"), ("TIMETZ", "timetz"),
    ("TIMESTAMP", "timestamp"), ("TIMESTAMPTZ", "timestamptz"), ("INTERVAL", "interval"),
    ("UUID", "uuid"), ("JSON", "json"), ("JSONB", "jsonb"), ("BYTEA", "bytea"),
    ("VARBINARY", "bytea"), ("INET", "inet"), ("CIDR", "cidr"), ("MACADDR", "macaddr"),
    ("MONEY", "money"), ("VOID", "void"),
];

pub(crate) fn normalise(sql_type: &str) -> String {
    let upper = sql_type.trim().to_uppercase();
    if let Some(inner) = upper
        .strip_prefix("ARRAY<")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        return format!("{}[]", normalise(inner).trim_end_matches("[]"));
    }
    let base = upper
        .split(['(', '<', '['])
        .next()
        .unwrap_or_default()
        .trim();
    SQL_TO_PG
        .iter()
        .find(|(name, _)| *name == base)
        .map_or_else(|| base.to_lowercase(), |(_, pg)| (*pg).into())
}

pub(crate) fn compare(
    ours: &Column,
    name: &str,
    server_type: &str,
    server_kind: &str,
) -> Option<String> {
    if ours.name != name {
        return Some(format!("name {:?}, server says {name:?}", ours.name));
    }
    if ["d", "e", "c"].contains(&server_kind) {
        return None;
    }
    if let Some(sql_type) = &ours.sql_type {
        let expected = normalise(sql_type);
        return (expected != server_type).then(|| {
            format!("column {name:?}: type {sql_type} ({expected}), server says {server_type}")
        });
    }
    let display = ours.display_type().unwrap_or_default();
    let python_type = display.strip_suffix(" | None").unwrap_or(&display);
    let untyped = match python_type {
        "" | "None" | "typing.Any" => true,
        "str" => server_type == "text",
        _ => false,
    };
    (!untyped).then(|| {
        format!("column {name:?}: {python_type} has no SQL type, server says {server_type}")
    })
}

pub(crate) type Server = (postgres::Client, HashMap<u32, (String, String)>);

pub(crate) static SERVER: LazyLock<Option<Mutex<Server>>> = LazyLock::new(|| {
    let dsn = std::env::var("SQLTY_PG_DSN").ok()?;
    let mut client =
        postgres::Client::connect(&dsn, postgres::NoTls).expect("connects to SQLTY_PG_DSN");
    let types = client
        .query(
            "SELECT t.oid, coalesce(e.typname || '[]', t.typname::text), coalesce(e.typtype, t.typtype)::text
             FROM pg_type t LEFT JOIN pg_type e ON t.typcategory = 'A' AND e.oid = t.typelem",
            &[],
        )
        .expect("reads pg_type");
    let types = types
        .iter()
        .map(|row| (row.get(0), (row.get(1), row.get(2))))
        .collect();
    Some(Mutex::new((client, types)))
});

fn load(client: &mut postgres::Client, case: &Case, rows: usize) {
    for (name, columns) in &case.tables {
        let values: Vec<&str> = columns
            .iter()
            .map(|(_, kind, not_null)| if *not_null { literal(kind) } else { "NULL" })
            .collect();
        let rows: String = (0..rows)
            .map(|i| format!("INSERT INTO {name} VALUES ({i}, {});", values.join(", ")))
            .collect();
        let table = ddl(&(name.clone(), columns.clone()));
        client
            .batch_execute(&format!(
                "DROP TABLE IF EXISTS {name} CASCADE; {table} {rows}"
            ))
            .expect("loads the tables");
    }
}

#[test]
fn server_agrees() {
    let Some(server) = SERVER.as_ref() else {
        return eprintln!("server_agrees: set SQLTY_PG_DSN to compare with a server");
    };
    check(
        |d| (cases(d), d.int(0, 2)),
        |(case, rows)| {
            let ours = analyzed(&case)?.1;
            let (client, types) = &mut *server
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            load(client, &case, rows);
            let bound = case.bound();
            let (Ok(statement), Ok(results)) =
                (client.prepare(&bound), client.simple_query(&bound))
            else {
                return Err(TestCaseError::reject("the server rejects the query"));
            };
            prop_assert_eq!(ours.len(), statement.columns().len());
            let mut problems: Vec<String> = ours
                .iter()
                .zip(statement.columns())
                .filter_map(|(column, described)| {
                    let oid = described.type_().oid();
                    let (server_type, kind) = types
                        .get(&oid)
                        .cloned()
                        .unwrap_or_else(|| (format!("oid {oid}"), "b".into()));
                    compare(column, described.name(), &server_type, &kind)
                })
                .collect();
            for result in &results {
                let SimpleQueryMessage::Row(row) = result else {
                    continue;
                };
                for (i, column) in ours.iter().enumerate() {
                    let python_type = column.display_type().unwrap_or_else(|| "typing.Any".into());
                    if row.get(i).is_none()
                        && !python_type.ends_with("None")
                        && python_type != "typing.Any"
                    {
                        problems.push(format!(
                            "column {:?} typed {python_type} holds NULL",
                            column.name
                        ));
                    }
                }
            }
            prop_assert!(
                problems.is_empty(),
                "{}\n{}\n  {}",
                case.schema(),
                case.query,
                problems.join("\n  ")
            );
            Ok(())
        },
    );
}

const SCALAR_TYPES: &str = "INT|INTEGER|SMALLINT|BIGINT|REAL|FLOAT|FLOAT(8)|DOUBLE PRECISION|NUMERIC|NUMERIC(10)\
    |NUMERIC(10, 2)|DECIMAL(5, 1)|DEC|DECFLOAT|CHAR|CHAR(3)|CHARACTER VARYING(9)|VARCHAR(20)|NVARCHAR(4)|TEXT|CLOB\
    |CHARACTER LARGE OBJECT|BINARY LARGE OBJECT|BLOB|BYTEA|BINARY(4)|VARBINARY(8)|BOOLEAN|BOOL|DATE|TIME|TIME(3)\
    |TIME WITH TIME ZONE|TIMESTAMP|TIMESTAMP(6) WITH TIME ZONE|TIMESTAMP WITHOUT TIME ZONE|TIMESTAMPTZ|INTERVAL\
    |INTERVAL DAY TO SECOND|INTERVAL YEAR TO MONTH|INTERVAL HOUR|JSON|JSONB|UUID|BIT(3)|BIT VARYING(5)|VARBIT|INET\
    |CIDR|MACADDR|MONEY|XML|INT4RANGE|TSTZRANGE|POINT|OID|REGCLASS|TSVECTOR";
#[rustfmt::skip]
const DIALECT_TYPES: [(&str, &str); 4] = [
    ("duckdb", "HUGEINT|UBIGINT|UTINYINT|STRUCT(a INT, b VARCHAR)|MAP(VARCHAR, INT)|UNION(n INT, s VARCHAR)"),
    ("mysql", "SIGNED|UNSIGNED|INT UNSIGNED|YEAR|DATETIME|DATETIME(6)|TINYTEXT|MEDIUMBLOB|ENUM('a', 'b')|SET('a', 'b')|TINYINT(1)"),
    ("postgres", ""),
    ("sqlite", "UNSIGNED_BIG_INT|NATIVE_CHARACTER|VARYING_CHARACTER|ANY|WIDGET"),
];

fn type_name(d: &mut Draw<'_>, own: &str) -> String {
    let scalars: Vec<&str> = SCALAR_TYPES
        .split('|')
        .chain(own.split('|').filter(|t| !t.is_empty()))
        .collect();
    let mut name = d.pick(&scalars).to_string();
    for _ in 0..d.int(0, 2) {
        name = match d.pick(&["[]", "[3]", " ARRAY", " MULTISET", "row"]) {
            "row" => format!("ROW(a {name}, b {})", d.pick(&scalars)),
            wrap => format!("{name}{wrap}"),
        };
    }
    name
}

static TOKENS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"'[^']*'|"[^"]*"|[A-Za-z_][\w.]*"#).expect("a regex"));

#[test]
fn type_names_map_to_valid_python_types() {
    let mut allowed: Vec<&str> = analyzer::python_types().into_iter().collect();
    allowed.extend(["list", "dict", "tuple", "typing.Literal", "None"]);
    check(
        |d| {
            let (dialect, own) = d.pick(&DIALECT_TYPES);
            (dialect, type_name(d, own))
        },
        |(dialect, name)| {
            let query = format!("SELECT CAST(x AS {name}) AS c");
            if analyzer::parse_error(&query, dialect).is_some() {
                return Ok(());
            }
            let columns = engine::analyze_select(&query, dialect, None);
            prop_assert!(
                columns.is_some(),
                "{}: {} parses but is not analyzed",
                dialect,
                query
            );
            let Some(python_type) = columns.unwrap_or_default().remove(0).display_type() else {
                return Ok(());
            };
            let parses = ruff_python_parser::parse_expression(&python_type).is_ok();
            prop_assert!(
                parses,
                "{}: {} -> {} does not parse",
                dialect,
                name,
                python_type
            );
            let unknown: Vec<&str> = TOKENS
                .find_iter(&python_type)
                .map(|token| token.as_str())
                .filter(|token| !token.starts_with(['\'', '"']) && !allowed.contains(token))
                .collect();
            prop_assert!(
                unknown.is_empty(),
                "{}: {} -> {} uses {:?}",
                dialect,
                name,
                python_type,
                unknown
            );
            Ok(())
        },
    );
}

const FETCH: &str = r#"
import asyncio, os, asyncpg, psycopg
from tests._value_types import matches

def fetch(driver, query):
    dsn = os.environ["SQLTY_PG_DSN"]
    if driver == "asyncpg":
        async def rows():
            conn = await asyncpg.connect(dsn)
            try:
                return [tuple(row) for row in await conn.fetch(query)]
            finally:
                await conn.close()
        return asyncio.run(rows())
    with psycopg.connect(dsn) as conn:
        return conn.execute(query).fetchall()

def check(driver, query, types):
    wrong = [
        f"{value!r} ({type(value).__name__}) is not {python_type}"
        for row in fetch(driver, query)
        for value, python_type in zip(row, types)
        if python_type is not None and not matches(value, python_type)
    ]
    assert not wrong, wrong
"#;

#[test]
fn driver_values_have_the_python_types() {
    let Some(server) = SERVER.as_ref() else {
        return eprintln!(
            "driver_values_have_the_python_types: set SQLTY_PG_DSN to compare with a server"
        );
    };
    if crate::python::run("import asyncpg, psycopg").is_err() {
        return eprintln!("driver_values_have_the_python_types: set SQLTY_FUZZ_PYTHON to a Python with psycopg and asyncpg");
    }
    let asyncpg = sqlty_sql::analyzer::TypeOverrides::new(
        &sqlty_python::config::driver_types("asyncpg", "postgres"),
        "postgres",
    )
    .expect("asyncpg's types");
    check(
        |d| (cases(d), d.int(1, 2), d.bool()),
        |(case, rows, use_asyncpg)| {
            let (driver, schema) = if use_asyncpg {
                let overrides = asyncpg.clone();
                (
                    "asyncpg",
                    analyzer::load_schema_with_overrides(&case.schema(), "postgres", overrides).0,
                )
            } else {
                ("psycopg", engine::schema(&case.schema(), "postgres"))
            };
            let query = case.bound();
            let columns = engine::analyze_select(&query, "postgres", Some(&schema));
            prop_assert!(columns.is_some(), "not analyzed");
            let types: Vec<String> = columns
                .unwrap_or_default()
                .iter()
                .map(|column| {
                    column
                        .display_type()
                        .map_or("None".into(), |t| crate::python::literal(&t))
                })
                .collect();
            let (client, _) = &mut *server
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            load(client, &case, rows);
            if client.prepare(&query).is_err() {
                return Err(TestCaseError::reject("the server rejects the query"));
            }
            let checked = crate::python::run(&format!(
                "{FETCH}\ncheck({driver:?}, {}, [{}])\n",
                crate::python::literal(&query),
                types.join(", ")
            ));
            prop_assert!(
                checked.is_ok(),
                "{}\n{}\n{driver}: {}",
                case.schema(),
                case.query,
                checked.unwrap_err()
            );
            Ok(())
        },
    );
}
