use std::sync::{LazyLock, Mutex};

use proptest::prelude::*;

use crate::draw::{check, Draw};
use crate::engine;
use crate::skip;

const TABLES: [&str; 2] = ["a", "b"];
const COLUMNS: [&str; 3] = ["c0", "c1", "c2"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Method {
    BTree,
    Hash,
    Trigram,
    Words,
}

#[derive(Clone, Debug)]
struct Index {
    name: String,
    table: &'static str,
    columns: Vec<&'static str>,
    expression: bool,
    method: Method,
    constraint: bool,
}

impl Index {
    fn leads(&self, column: &str) -> bool {
        matches!(self.method, Method::BTree | Method::Hash)
            && !self.expression
            && self.columns.first() == Some(&column)
    }

    fn finds(&self, column: &str) -> bool {
        match self.method {
            Method::BTree | Method::Hash => self.leads(column),
            Method::Trigram => self.columns.contains(&column),
            Method::Words => false,
        }
    }

    fn reads(&self, column: &str) -> bool {
        self.columns.contains(&column)
    }

    fn serves(&self, probe: Probe) -> bool {
        match probe {
            Probe::Column(column) => self.finds(column),
            Probe::Lower(column) => {
                self.method == Method::BTree && self.expression && self.columns[0] == column
            }
            Probe::None => false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Probe {
    Column(&'static str),
    Lower(&'static str),
    None,
}

#[derive(Debug)]
struct Case {
    schema: String,
    query: String,
    expected: Option<&'static str>,
}

fn create(d: &mut Draw<'_>, name: String) -> (String, Index) {
    let table = d.pick(&TABLES);
    let method = d.pick(&[
        Method::BTree,
        Method::BTree,
        Method::Hash,
        Method::Trigram,
        Method::Words,
    ]);
    let mut columns = match method {
        Method::BTree => d.subset(&COLUMNS, 1, 2),
        _ => vec![d.pick(&COLUMNS)],
    };
    let expression = method == Method::Words || (method == Method::BTree && d.int(0, 3) == 0);
    if expression {
        columns.truncate(1);
    }
    let constraint = method == Method::BTree && !expression && d.int(0, 3) == 0;
    let index = Index {
        name: name.clone(),
        table,
        columns: columns.clone(),
        expression,
        method,
        constraint,
    };
    let parts = match method {
        Method::BTree if expression => format!("(lower({}))", columns[0]),
        Method::BTree => format!("({})", columns.join(", ")),
        Method::Hash => format!("USING hash ({})", columns[0]),
        Method::Trigram => format!("USING gin ({} gin_trgm_ops)", columns[0]),
        Method::Words => format!("USING gin (to_tsvector('simple', {}))", columns[0]),
    };
    let sql = match constraint {
        true => format!(
            "ALTER TABLE {table} ADD CONSTRAINT {name} UNIQUE ({});",
            columns.join(", ")
        ),
        false => format!("CREATE INDEX {name} ON {table} {parts};"),
    };
    (sql, index)
}

fn schema(d: &mut Draw<'_>) -> (String, Vec<Index>) {
    let mut sql: String = TABLES
        .iter()
        .map(|t| format!("CREATE TABLE {t} (id INTEGER PRIMARY KEY, c0 TEXT, c1 TEXT, c2 TEXT);\n"))
        .collect();
    let mut indexes: Vec<Index> = Vec::new();
    for step in 0..d.int(0, 7) {
        match d.int(0, 5) {
            0..=2 => {
                let (statement, index) = create(d, format!("i{step}"));
                sql.push_str(&statement);
                indexes.push(index);
            }
            3 if !indexes.is_empty() => {
                let at = d.int(0, indexes.len() - 1);
                let index = indexes.remove(at);
                sql.push_str(&match index.constraint {
                    true => format!(
                        "ALTER TABLE {} DROP CONSTRAINT {};",
                        index.table, index.name
                    ),
                    false => format!("DROP INDEX {};", index.name),
                });
            }
            4 if !indexes.is_empty() => {
                let at = d.int(0, indexes.len() - 1);
                let renamed = format!("r{step}");
                sql.push_str(&format!(
                    "ALTER INDEX {} RENAME TO {renamed};",
                    indexes[at].name
                ));
                indexes[at].name = renamed;
            }
            _ => {
                let (table, column) = (d.pick(&TABLES), d.pick(&COLUMNS));
                sql.push_str(&format!(
                    "ALTER TABLE {table} DROP COLUMN {column}; ALTER TABLE {table} ADD COLUMN {column} TEXT;"
                ));
                indexes.retain(|index| index.table != table || !index.reads(column));
            }
        }
        sql.push('\n');
    }
    (sql, indexes)
}

fn like(d: &mut Draw<'_>, indexes: &[Index]) -> (String, Option<&'static str>) {
    let (table, column) = (d.pick(&TABLES), d.pick(&COLUMNS));
    let op = d.pick(&["LIKE", "ILIKE", "NOT LIKE"]);
    let pattern = d.pick(&["'%x'", "'_x'", "'x%'", "'%' || 'x'"]);
    let on = |index: &&Index| index.table == table;
    let (extra, probed) = match d.int(0, 3) {
        0 => (" AND id = 1".to_string(), true),
        1 => {
            let other = d.pick(&COLUMNS);
            let held = indexes.iter().filter(on).any(|index| index.reads(other));
            (format!(" AND {other} = 'v'"), held)
        }
        _ => (String::new(), false),
    };
    let wildcard = op != "NOT LIKE" && (pattern.starts_with("'%") || pattern.starts_with("'_"));
    let led = indexes.iter().filter(on).any(|index| index.leads(column));
    let other = indexes.iter().filter(on).any(|index| {
        matches!(index.method, Method::Trigram | Method::Words) && index.reads(column)
    });
    let expected = (wildcard && led && !other && !probed).then_some("leading-wildcard-like");
    (
        format!("SELECT id FROM {table} WHERE {column} {op} {pattern}{extra}"),
        expected,
    )
}

fn or_join(d: &mut Draw<'_>, indexes: &[Index]) -> (String, Option<&'static str>) {
    let kind = d.pick(&["JOIN", "LEFT JOIN", "RIGHT JOIN"]);
    let mut drawn: Vec<(String, [Probe; 2])> = Vec::new();
    for _ in 0..d.int(2, 3) {
        let (left, right) = (d.pick(&COLUMNS), d.pick(&COLUMNS));
        let op = d.pick(&["=", "=", ">=", "<>"]);
        let (l, r, probe) = match d.int(0, 4) {
            0 => (
                format!("lower(a.{left})"),
                format!("b.{right}"),
                [Probe::Lower(left), Probe::Column(right)],
            ),
            1 => (
                format!("a.{left}"),
                format!("lower(b.{right})"),
                [Probe::Column(left), Probe::Lower(right)],
            ),
            _ => (
                format!("a.{left}"),
                format!("b.{right}"),
                [Probe::Column(left), Probe::Column(right)],
            ),
        };
        let (text, swapped) = (format!("{l} {op} {r}"), format!("{r} {op} {l}"));
        let text = match d.bool() {
            true => text,
            false => swapped.clone(),
        };
        if drawn
            .iter()
            .all(|(seen, _)| *seen != text && *seen != swapped)
        {
            drawn.push((text, if op == "=" { probe } else { [Probe::None; 2] }));
        }
    }
    let probes: Vec<[Probe; 2]> = drawn.iter().map(|(_, probe)| *probe).collect();
    let branches: Vec<String> = drawn.into_iter().map(|(text, _)| text).collect();
    let equality = d.int(0, 4) == 0;
    let condition = match equality {
        true => format!("a.id = b.id AND ({})", branches.join(" OR ")),
        false => branches.join(" OR "),
    };
    let served = |side: usize| {
        probes.iter().all(|probe| {
            indexes
                .iter()
                .any(|index| index.table == TABLES[side] && index.serves(probe[side]))
        })
    };
    let inner = match kind {
        "JOIN" => [true, true],
        "LEFT JOIN" => [false, true],
        _ => [true, false],
    };
    let reported =
        branches.len() > 1 && !equality && !(0..2).any(|side| inner[side] && served(side));
    (
        format!("SELECT a.id FROM a {kind} b ON {condition}"),
        reported.then_some("unindexed-or-join"),
    )
}

fn cases(d: &mut Draw<'_>) -> Case {
    let (schema, indexes) = schema(d);
    let (query, expected) = match d.bool() {
        true => like(d, &indexes),
        false => or_join(d, &indexes),
    };
    Case {
        schema,
        query,
        expected,
    }
}

fn reported(case: &Case) -> (Option<&'static str>, Vec<(&'static str, String)>) {
    let schema = engine::schema(&case.schema, "postgres");
    let source = format!("q = \"\"\"--sql\n{}\"\"\"\n", case.query);
    let rules = [
        ("leading-wildcard-like", "warn"),
        ("unindexed-or-join", "warn"),
    ];
    let all = engine::check_with(&source, "postgres", &schema, None, &rules);
    let found = all
        .iter()
        .map(|(rule, _)| *rule)
        .find(|rule| matches!(*rule, "leading-wildcard-like" | "unindexed-or-join"));
    (found, all)
}

#[test]
fn index_rules_report_what_the_indexes_cannot_serve() {
    check(cases, |case| {
        let (found, all) = reported(&case);
        prop_assert_eq!(
            found,
            case.expected,
            "{:?} for\n{}\n{}",
            all,
            case.schema,
            case.query
        );
        Ok(())
    });
}

static SERVER: LazyLock<Option<Mutex<(postgres::Client, String)>>> = LazyLock::new(|| {
    let dsn = std::env::var("SQLTY_PG_DSN").ok()?;
    let mut client =
        postgres::Client::connect(&dsn, postgres::NoTls).expect("connects to SQLTY_PG_DSN");
    client
        .batch_execute("CREATE EXTENSION IF NOT EXISTS pg_trgm")
        .expect("pg_trgm is available");
    let trigrams: String = client
        .query_one(
            "SELECT nspname::text FROM pg_extension JOIN pg_namespace n ON n.oid = extnamespace
             WHERE extname = 'pg_trgm'",
            &[],
        )
        .expect("pg_trgm has a schema")
        .get(0);
    Some(Mutex::new((client, trigrams)))
});

#[test]
fn server_plans_agree_with_the_index_rules() {
    let Some(server) = SERVER.as_ref() else {
        return skip::missing(
            "server_plans_agree_with_the_index_rules",
            "SQLTY_PG_DSN to compare with a server",
        );
    };
    check(cases, |case| {
        let (found, all) = reported(&case);
        let mut server = server
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (client, trigrams) = &mut *server;
        client
            .batch_execute(&format!(
                "DROP SCHEMA IF EXISTS idx CASCADE; CREATE SCHEMA idx; SET search_path TO idx, {trigrams};
                 SET enable_seqscan = off;
                 {}
                 INSERT INTO a SELECT g, g::text, g::text, g::text FROM generate_series(1, 1000) g;
                 INSERT INTO b SELECT * FROM a;
                 ANALYZE a; ANALYZE b;",
                case.schema
            ))
            .expect("the schema loads");
        let plan: String = client
            .query(&format!("EXPLAIN {}", case.query), &[])
            .expect("the query plans")
            .iter()
            .map(|row| row.get::<_, String>(0) + "\n")
            .collect();
        let leading: Vec<(String, String)> = client
            .query(
                "SELECT c.relname::text, coalesce(a.attname::text, '') FROM pg_index i
                 JOIN pg_class c ON c.oid = i.indexrelid
                 JOIN pg_namespace n ON n.oid = c.relnamespace AND n.nspname = 'idx'
                 LEFT JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = i.indkey[0]",
                &[],
            )
            .expect("the indexes list")
            .iter()
            .map(|row| (row.get(0), row.get(1)))
            .collect();
        let served = match case.query.contains(" ON ") {
            true => {
                (plan.contains("BitmapOr") && probes_lead(&plan, &leading))
                    || plan.contains("Hash Cond")
                    || plan.contains("Merge Cond")
                    || !(plan.contains("Join") || plan.contains("Nested Loop"))
                    || !case.query.contains(" OR ")
            }
            false => plan.contains("Index Cond") || plan.contains("Recheck Cond"),
        };
        let wildcard_unserved = !case.query.contains(" ON ") && found.is_none() && !served;
        prop_assert!(
            found.is_none() == served || wildcard_unserved,
            "sqlty {:?} ({:?}) but PostgreSQL plans\n{}for\n{}\n{}",
            found,
            all,
            plan,
            case.schema,
            case.query
        );
        Ok(())
    });
}

fn probes_lead(plan: &str, leading: &[(String, String)]) -> bool {
    let mut index = "";
    plan.lines().all(|line| {
        if let Some((_, rest)) = line.split_once(" Index Scan on ") {
            index = rest.split_whitespace().next().unwrap_or("");
        }
        let Some((_, condition)) = line.split_once("Index Cond: (") else {
            return true;
        };
        let mut words = condition.split_whitespace();
        let (column, op) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let expression = |first: &str| first.is_empty() && column.starts_with("lower(");
        op == "="
            && leading
                .iter()
                .any(|(name, first)| name == index && (first == column || expression(first)))
    })
}
