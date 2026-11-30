//! Every function and operator of the PostgreSQL extensions sqlty types, with `SQLTY_PG_DSN`
//! against the server: called on typed NULLs it must agree on the type, and called on drawn
//! values it returns NULL only where sqlty allows it.

use std::sync::LazyLock;

use postgres::SimpleQueryMessage;
use proptest::prelude::*;

use sqlty_sql::analyzer;

use crate::analyzer::{compare, SERVER};
use crate::draw::check;
use crate::engine;

const EXTENSIONS: [&str; 7] = [
    "fuzzystrmatch",
    "hstore",
    "intarray",
    "ltree",
    "pg_trgm",
    "pgcrypto",
    "vector",
];

/// Argument types no call can spell as a typed NULL.
const PSEUDO: [&str; 6] = [
    "internal",
    "trigger",
    "cstring",
    "anyelement",
    "anyarray",
    "\"any\"",
];

/// Values of each argument type, for the calls that take only these.
#[rustfmt::skip]
const VALUES: [(&str, &[&str]); 14] = [
    ("text", &["''", "'a.b'", "'Ab c'", "'ü'"]),
    ("integer", &["0", "2", "-1"]),
    ("integer[]", &["'{}'", "'{1,2}'", "'{3,1,3}'"]),
    ("boolean", &["true", "false"]),
    ("real", &["0", "0.5", "-1"]),
    ("double precision", &["0", "0.5", "-1"]),
    ("bytea", &["'\\x'", "'\\x0102'"]),
    ("hstore", &["''", "'a=>1, b=>2'", "'a=>NULL'"]),
    ("text[]", &["'{}'", "'{a,b}'", "'{a,NULL}'"]),
    ("ltree", &["''", "'a.b'", "'a'"]),
    ("ltree[]", &["'{}'", "'{a.b,a}'"]),
    ("lquery", &["'*.b'", "'a.*'", "'*'"]),
    ("ltxtquery", &["'b'", "'a & b'", "'!a'"]),
    ("vector", &["'[1,2]'", "'[0,0]'"]),
];

/// Each call of `extension`: the function or operator, whether it is an operator, and its
/// argument types.
type Call = (String, bool, Vec<String>);

fn calls(client: &mut postgres::Client, extension: &str) -> Vec<Call> {
    client
        .query(
            "SELECT p.proname::text, false, coalesce(array_agg(format_type(a.t, NULL) ORDER BY a.n) FILTER (WHERE a.t IS NOT NULL), '{}')
             FROM pg_proc p JOIN pg_depend d ON d.objid = p.oid AND d.deptype = 'e'
             JOIN pg_extension x ON x.oid = d.refobjid AND x.extname = $1
             LEFT JOIN unnest(p.proargtypes::oid[]) WITH ORDINALITY a(t, n) ON true
             WHERE p.prokind = 'f' AND NOT p.proretset
             GROUP BY p.oid, p.proname
             HAVING bool_and(a.t IS NULL OR format_type(a.t, NULL) <> ALL($2))
                AND format_type(p.prorettype, NULL) <> ALL($2)
             UNION ALL
             SELECT o.oprname::text, true, ARRAY[format_type(o.oprleft, NULL), format_type(o.oprright, NULL)]
             FROM pg_operator o JOIN pg_depend d ON d.objid = o.oid AND d.deptype = 'e'
             JOIN pg_extension x ON x.oid = d.refobjid AND x.extname = $1
             WHERE o.oprleft <> 0 AND o.oprright <> 0
             ORDER BY 1, 3",
            &[&extension, &PSEUDO.to_vec()],
        )
        .expect("reads the extension's functions")
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect()
}

/// The query calling `call` on `args`, with an operator `spaced` from them or not.
fn query((name, operator, _): &Call, args: &[String], spaced: bool) -> String {
    let space = if spaced { " " } else { "" };
    let call = if *operator {
        format!("{}{space}{name}{space}{}", args[0], args[1])
    } else {
        format!("{name}({})", args.join(", "))
    };
    format!("SELECT {call} AS r")
}

/// The extensions the server has, created, with the calls of each.
static CALLS: LazyLock<Vec<(&str, Call)>> = LazyLock::new(|| {
    let Some(server) = SERVER.as_ref() else {
        return Vec::new();
    };
    let (client, _) = &mut *server
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut found = Vec::new();
    for extension in EXTENSIONS {
        if client
            .batch_execute(&format!("CREATE EXTENSION IF NOT EXISTS {extension}"))
            .is_err()
        {
            eprintln!("{extension}: not available");
            continue;
        }
        found.extend(
            calls(client, extension)
                .into_iter()
                .map(|call| (extension, call)),
        );
    }
    found
});

fn schema(extension: &str) -> analyzer::Schema {
    engine::schema(&format!("CREATE EXTENSION {extension};"), "postgres")
}

#[test]
fn extension_calls_have_the_server_types() {
    let Some(server) = SERVER.as_ref() else {
        return eprintln!(
            "extension_calls_have_the_server_types: set SQLTY_PG_DSN to compare with a server"
        );
    };
    let mut problems = Vec::new();
    for ((extension, call), spaced) in CALLS.iter().flat_map(|c| [(c, true), (c, false)]) {
        let nulls: Vec<String> = call.2.iter().map(|t| format!("NULL::{t}")).collect();
        let sql = query(call, &nulls, spaced);
        let (client, types) = &mut *server
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Ok(statement) = client.prepare(&sql) else {
            continue;
        };
        let ours = engine::analyze_select(&sql, "postgres", Some(&schema(extension)));
        let Some(column) = ours.as_ref().and_then(|columns| columns.first()) else {
            problems.push(format!("{sql}: not analyzed"));
            continue;
        };
        if column.sql_type.is_none() && column.python_type.is_none() {
            continue;
        }
        let oid = statement.columns()[0].type_().oid();
        let (server_type, kind) = types.get(&oid).cloned().unwrap_or_else(|| {
            let row = client
                .query_one(
                    "SELECT typname::text, typtype::text FROM pg_type WHERE oid = $1",
                    &[&oid],
                )
                .expect("reads the type");
            (row.get(0), row.get(1))
        });
        if let Some(problem) = compare(column, "r", &server_type, &kind) {
            problems.push(format!("{sql}: {problem}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn extension_calls_return_null_only_where_typed() {
    let Some(server) = SERVER.as_ref() else {
        return eprintln!("extension_calls_return_null_only_where_typed: set SQLTY_PG_DSN to compare with a server");
    };
    let valued: Vec<&(&str, Call)> = CALLS
        .iter()
        .filter(|(_, (_, _, args))| {
            args.iter()
                .all(|t| VALUES.iter().any(|(name, _)| name == t))
        })
        .collect();
    check(
        |d| {
            let (extension, call) = d.pick(&valued);
            let args: Vec<String> = call
                .2
                .iter()
                .map(|t| {
                    let (_, values) = VALUES.iter().find(|(name, _)| name == t).expect("a value");
                    format!("{}::{t}", d.pick(values))
                })
                .collect();
            (*extension, query(call, &args, d.bool()))
        },
        |(extension, sql)| {
            let results = {
                let (client, _) = &mut *server
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                client.simple_query(&sql)
            };
            let Ok(results) = results else {
                return Err(TestCaseError::reject("the server rejects the values"));
            };
            let ours = engine::analyze_select(&sql, "postgres", Some(&schema(extension)));
            let Some(python_type) = ours
                .as_ref()
                .and_then(|columns| columns.first())
                .and_then(|column| column.display_type())
            else {
                return Ok(());
            };
            for message in &results {
                if let SimpleQueryMessage::Row(row) = message {
                    prop_assert!(
                        row.get(0).is_some()
                            || python_type.ends_with(" | None")
                            || python_type == "typing.Any",
                        "{sql}: typed {python_type}, the server returns NULL"
                    );
                }
            }
            Ok(())
        },
    );
}
