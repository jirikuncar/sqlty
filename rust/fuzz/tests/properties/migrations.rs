use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use proptest::prelude::*;
use sqlty_rules::Group;
use sqlty_sql::migrations::{check as findings, check_with, Finding, Migration, Rule};

use crate::draw::{check, Draw};

const BASELINE: &str = "
CREATE TYPE mood AS ENUM ('ok');
CREATE TABLE teams (id BIGINT PRIMARY KEY, name TEXT);
CREATE TABLE users (
    id BIGINT PRIMARY KEY,
    team_id BIGINT REFERENCES teams (id),
    email TEXT NOT NULL,
    mood mood,
    score INT CHECK (score > 0)
);
CREATE UNIQUE INDEX users_email ON users (email);
CREATE TABLE events (at DATE NOT NULL, kind TEXT) PARTITION BY RANGE (at);
CREATE TABLE events_default PARTITION OF events DEFAULT;
CREATE TABLE events_old (at DATE NOT NULL, kind TEXT, CHECK (at < '2020-01-01'));
";

const OLD: [&str; 3] = ["users", "teams", "events_old"];
const NEW: [&str; 2] = ["fresh", "\"Fresh\""];

#[rustfmt::skip]
const ON_TABLE: &[&str] = &[
    "ALTER TABLE {t} ADD COLUMN extra INT",
    "ALTER TABLE {t} ADD COLUMN extra INT NOT NULL",
    "ALTER TABLE {t} ADD COLUMN extra INT NOT NULL DEFAULT 0",
    "ALTER TABLE {t} ADD COLUMN extra BIGINT GENERATED ALWAYS AS IDENTITY",
    "ALTER TABLE {t} ADD COLUMN extra mood DEFAULT 'ok'",
    "ALTER TABLE {t} ALTER COLUMN {c} TYPE TEXT",
    "ALTER TABLE {t} ALTER COLUMN {c} TYPE VARCHAR(10)",
    "ALTER TABLE {t} ALTER COLUMN {c} SET NOT NULL",
    "ALTER TABLE {t} ALTER COLUMN {c} DROP NOT NULL",
    "ALTER TABLE {t} ADD CONSTRAINT c_check CHECK ({c} IS NOT NULL) NOT VALID",
    "ALTER TABLE {t} VALIDATE CONSTRAINT c_check",
    "ALTER TABLE {t} ADD CONSTRAINT c_check CHECK ({c} IS NOT NULL)",
    "ALTER TABLE {t} ADD CONSTRAINT c_fk FOREIGN KEY ({c}) REFERENCES teams (id)",
    "ALTER TABLE {t} ADD CONSTRAINT c_fk FOREIGN KEY ({c}) REFERENCES teams (id) NOT VALID",
    "ALTER TABLE {t} ADD UNIQUE ({c})",
    "ALTER TABLE {t} ADD PRIMARY KEY ({c})",
    "ALTER TABLE {t} DROP CONSTRAINT {t}_pkey",
    "ALTER TABLE {t} DROP COLUMN {c}",
    "ALTER TABLE {t} RENAME TO renamed",
    "ALTER TABLE {t} REPLICA IDENTITY FULL",
    "ALTER TABLE {t} REPLICA IDENTITY NOTHING",
    "ALTER TABLE {t} REPLICA IDENTITY DEFAULT",
    "ALTER TABLE {t} DISABLE TRIGGER ALL",
    "ALTER TABLE {t} SET (fillfactor = 70)",
    "ALTER TABLE {t} SET TABLESPACE slow",
    "CREATE INDEX ON {t} ({c})",
    "CREATE INDEX CONCURRENTLY ON {t} ({c})",
    "CREATE INDEX CONCURRENTLY IF NOT EXISTS i ON {t} ({c})",
    "CREATE UNIQUE INDEX i ON {t} ({c})",
    "DROP INDEX i",
    "DROP INDEX CONCURRENTLY i",
    "REINDEX TABLE {t}",
    "CLUSTER {t}",
    "VACUUM FULL {t}",
    "VACUUM {t}",
    "VACUUM (ANALYZE) {t}",
    "LOCK TABLE {t}",
    "LOCK TABLE {t} IN SHARE MODE",
    "TRUNCATE {t}",
    "TRUNCATE {t} CASCADE",
    "UPDATE {t} SET {c} = {c}",
    "UPDATE {t} SET {c} = {c} WHERE {c} BETWEEN 1 AND 100",
    "UPDATE {t} SET {c} = {c} WHERE id IN (SELECT id FROM {t} LIMIT 100)",
    "DELETE FROM {t} WHERE {c} IS NULL",
    "INSERT INTO {t} SELECT * FROM users",
    "ALTER TABLE events ATTACH PARTITION {t} FOR VALUES FROM ('2019-01-01') TO ('2020-01-01')",
    "ALTER TABLE events DETACH PARTITION {t}",
    "ALTER TABLE events DETACH PARTITION {t} CONCURRENTLY",
    "DROP TABLE {t}",
    "DROP TABLE {t} CASCADE",
];

#[rustfmt::skip]
const OTHER: &[&str] = &[
    "ALTER TYPE mood ADD VALUE 'meh'",
    "ALTER TYPE mood ADD VALUE IF NOT EXISTS 'meh' BEFORE 'ok'",
    "UPDATE users SET mood = 'meh'",
    "SELECT 'meh'::mood",
    "CREATE TYPE color AS ENUM ('red')",
    "SET lock_timeout = '1s'",
    "SET LOCAL lock_timeout = '1s'",
    "RESET lock_timeout",
    "SET statement_timeout = 0",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "SAVEPOINT s",
    "ROLLBACK TO SAVEPOINT s",
    "CREATE TABLE copy (LIKE users INCLUDING ALL)",
    "CREATE TABLE events_2021 PARTITION OF events FOR VALUES FROM ('2021-01-01') TO ('2022-01-01')",
    "CREATE MATERIALIZED VIEW mv AS SELECT * FROM users",
    "REFRESH MATERIALIZED VIEW mv",
    "SELECT 1",
];

const COLUMNS: [&str; 2] = ["id", "team_id"];

fn on(draw: &mut Draw<'_>, tables: &[&str]) -> String {
    draw.pick(ON_TABLE)
        .replace("{t}", draw.pick(tables))
        .replace("{c}", draw.pick(&COLUMNS))
}

fn migration(draw: &mut Draw<'_>) -> Vec<String> {
    let mut statements = Vec::new();
    for table in NEW {
        if draw.bool() {
            statements.push(format!(
                "CREATE TABLE {table} (id BIGINT PRIMARY KEY, team_id BIGINT REFERENCES teams (id))"
            ));
        }
    }
    let tables: Vec<&str> = OLD.iter().chain(&NEW).copied().collect();
    statements.extend(draw.list(1, 16, |draw| match draw.int(0, 2) {
        0 => draw.pick(OTHER).to_string(),
        _ => on(draw, &tables),
    }));
    statements
}

fn file(statements: &[String], separator: &str) -> String {
    statements
        .iter()
        .map(|statement| format!("{statement};"))
        .collect::<Vec<_>>()
        .join(separator)
}

fn rules(found: &[Finding]) -> Vec<Rule> {
    found.iter().map(|finding| finding.rule).collect()
}

fn spans_hold(sql: &str, found: &[Finding]) -> Result<(), TestCaseError> {
    for finding in found {
        let span = &finding.span;
        prop_assert!(
            span.start <= span.end && span.end <= sql.len(),
            "{finding:?}"
        );
        prop_assert!(sql.is_char_boundary(span.start) && sql.is_char_boundary(span.end));
    }
    prop_assert!(found.is_sorted_by_key(|finding| finding.span.start));
    Ok(())
}

#[test]
fn migration_findings_are_stable() {
    check(
        |draw| {
            (
                migration(draw),
                draw.pick(&["\n", "\n\n-- note\n", " /* c */ "]),
            )
        },
        |(statements, separator)| {
            let sql = file(&statements, "\n");
            let found = findings(BASELINE, &[&sql]).remove(0);
            spans_hold(&sql, &found)?;
            prop_assert_eq!(&found, &findings(BASELINE, &[&sql]).remove(0));
            let spaced = file(&statements, separator);
            prop_assert_eq!(
                rules(&found),
                rules(&findings(BASELINE, &[&spaced]).remove(0))
            );
            let applied = format!("{BASELINE}\n{sql}");
            prop_assert_eq!(findings(&applied, &[&sql]), [Vec::new()]);
            Ok(())
        },
    );
}

fn timed(sql: &str) -> Vec<Finding> {
    let file = Migration {
        lock_timeout_max: Some("500ms"),
        ..Migration::new(sql)
    };
    let mut found = check_with(BASELINE, &[file], &[]).remove(0);
    let concurrent =
        |finding: &&Finding| finding.rule == Rule::MissingConcurrently && !finding.fix.is_empty();
    let concurrent = found.iter().filter(concurrent);
    let concurrent: HashSet<usize> = concurrent.map(|finding| finding.span.start).collect();
    for finding in &mut found {
        if finding.rule == Rule::MissingLockTimeout && concurrent.contains(&finding.span.start) {
            finding.fix.clear();
        }
    }
    found
}

fn fixed(sql: &str) -> Result<String, TestCaseError> {
    let mut edits: Vec<_> = timed(sql).into_iter().flat_map(|found| found.fix).collect();
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let apart = edits
        .windows(2)
        .all(|pair| pair[0].0.end <= pair[1].0.start);
    prop_assert!(apart, "{edits:?} in\n{sql}");
    let mut fixed = sql.to_string();
    for (range, text) in edits.into_iter().rev() {
        fixed.replace_range(range, &text);
    }
    Ok(fixed)
}

#[test]
fn fixes_settle_in_two_passes_and_add_no_rule() {
    check(
        |draw| {
            let separator = draw.pick(&["\n", "\n\n-- note\n", " /* c */ ", " ", "\r\n"]);
            file(&migration(draw), separator)
        },
        |sql| {
            let settled = fixed(&fixed(&sql)?)?;
            prop_assert_eq!(&settled, &fixed(&settled)?, "from\n{}", sql);
            let before: HashSet<Rule> = rules(&timed(&sql)).into_iter().collect();
            let added = rules(&timed(&settled));
            let added: Vec<Rule> = added.into_iter().filter(|r| !before.contains(r)).collect();
            prop_assert!(added.is_empty(), "{added:?} in\n{settled}\nfrom\n{sql}");
            Ok(())
        },
    );
}

const ANY_TABLE: [Rule; 4] = [
    Rule::ConcurrentlyInTransaction,
    Rule::EnumValueInTransaction,
    Rule::ConcurrentIndexIfNotExists,
    Rule::MissingLockTimeout,
];

#[test]
fn tables_the_migration_creates_are_exempt() {
    check(
        |draw| {
            let table = draw.pick(&NEW);
            let mut statements = vec![
                format!("CREATE TABLE {table} (id BIGINT PRIMARY KEY, team_id BIGINT)"),
                format!("CREATE INDEX i ON {table} (id)"),
            ];
            statements.extend(
                draw.list(1, 12, |draw| match draw.int(0, 3) {
                    0 => draw
                        .pick(&["BEGIN", "COMMIT", "SET LOCAL lock_timeout = '1s'"])
                        .to_string(),
                    _ => on(draw, &[table]),
                })
                .into_iter()
                .filter(|statement| {
                    !statement.contains("events") && !statement.starts_with("INSERT")
                }),
            );
            statements
        },
        |statements| {
            let sql = file(&statements, "\n");
            let found = findings(BASELINE, &[&sql]).remove(0);
            let exempt: Vec<_> = rules(&found)
                .into_iter()
                .filter(|rule| !matches!(rule.group(), Group::SchemaStyle | Group::Security))
                .filter(|rule| !ANY_TABLE.contains(rule))
                .collect();
            prop_assert!(exempt.is_empty(), "{exempt:?} in\n{sql}");
            Ok(())
        },
    );
}

#[rustfmt::skip]
const TOKENS: &[&str] = &[
    "ALTER", "TABLE", "INDEX", "TYPE", "ADD", "DROP", "VALUE", "CONSTRAINT", "COLUMN", "CREATE", "UNIQUE",
    "CONCURRENTLY", "IF", "NOT", "EXISTS", "ON", "users", "teams", "events", "\"users\"", "public.users",
    "PRIMARY", "KEY", "REFERENCES", "CHECK", "VALID", "VALIDATE", "ATTACH", "DETACH", "PARTITION", "OF",
    "FOR", "VALUES", "FROM", "TO", "DEFAULT", "REPLICA", "IDENTITY", "USING", "FULL", "NOTHING", "RENAME",
    "TRUNCATE", "CASCADE", "UPDATE", "SET", "WHERE", "DELETE", "INSERT", "INTO", "LOCK", "IN", "MODE",
    "BEGIN", "COMMIT", "ROLLBACK", "LOCAL", "lock_timeout", "=", "'1s'", "(", ")", ",", ";", ";", "::",
    "'meh'", "mood", "id", "AS", "LIKE", "INCLUDING", "ALL", "TRIGGER", "DISABLE", "WITH", "SELECT", "*",
    "LIMIT", "BETWEEN", "AND", "OR", "1", "--", "/*", "*/", "'", "\"", "$$", "é", "\u{0}", "\n", "BEGIN ATOMIC",
];

#[test]
fn any_token_soup_is_judged_with_spans_inside_the_text() {
    check(
        |draw| draw.list(0, 60, |draw| draw.pick(TOKENS)).join(" "),
        |sql| {
            let found = findings(BASELINE, &[&sql, &sql]);
            for found in &found {
                spans_hold(&sql, found)?;
            }
            for found in &findings(&sql, &[BASELINE]) {
                spans_hold(BASELINE, found)?;
            }
            Ok(())
        },
    );
}

static SERVER: LazyLock<Option<Mutex<postgres::Client>>> = LazyLock::new(|| {
    let dsn = std::env::var("SQLTY_PG_DSN").ok()?;
    let client =
        postgres::Client::connect(&dsn, postgres::NoTls).expect("connects to SQLTY_PG_DSN");
    Some(Mutex::new(client))
});

const WITH_ROWS: &str = "SELECT string_agg(oid::text, ',') FROM pg_class
    WHERE relnamespace = 'migration'::regnamespace
    AND relname IN ('users', 'teams', 'events_old', 'events_default')";

const WRITE_LOCKS: &str = "SELECT DISTINCT relation::oid::text FROM pg_locks
    WHERE pid = pg_backend_pid() AND relation::oid::text = ANY(string_to_array($1, ','))
    AND mode IN ('ShareLock', 'ShareRowExclusiveLock', 'ExclusiveLock', 'AccessExclusiveLock')";

struct Ran {
    statements: usize,
    error: Option<String>,
    two_tables: bool,
}

fn run_on_server(client: &mut postgres::Client, statements: &[String]) -> Ran {
    client
        .batch_execute(
            "ROLLBACK; DROP SCHEMA IF EXISTS migration CASCADE; CREATE SCHEMA migration;
             SET search_path TO migration",
        )
        .expect("a fresh schema");
    client
        .batch_execute(&format!(
            "{BASELINE}
            INSERT INTO teams VALUES (1, 'a');
            INSERT INTO users VALUES (1, 1, 'a@b', 'ok', 1);
            INSERT INTO events VALUES ('2025-01-01', 'a');
            INSERT INTO events_old VALUES ('2019-06-01', 'a');"
        ))
        .expect("the baseline runs");
    let mut ran = Ran {
        statements: 0,
        error: None,
        two_tables: false,
    };
    let tables: String = client
        .query_one(WITH_ROWS, &[])
        .expect("reads pg_class")
        .get(0);
    let mut held = HashSet::new();
    for statement in statements {
        ran.statements += 1;
        if let Err(error) = client.batch_execute(statement) {
            ran.error = error.code().map(|code| code.code().to_string());
            return ran;
        }
        let locked: HashSet<String> = client
            .query(WRITE_LOCKS, &[&tables])
            .expect("reads pg_locks")
            .iter()
            .map(|row| row.get(0))
            .collect();
        ran.two_tables |= !held.is_empty() && !locked.is_subset(&held);
        held = locked;
    }
    ran
}

#[test]
fn server_agrees_on_migrations() {
    let Some(server) = SERVER.as_ref() else {
        return eprintln!("server_agrees_on_migrations: set SQLTY_PG_DSN to compare with a server");
    };
    check(
        |draw| {
            draw.list(1, 12, |draw| match draw.int(0, 4) {
                0 => draw
                    .pick(&[
                        "BEGIN",
                        "COMMIT",
                        "ROLLBACK",
                        "SET LOCAL lock_timeout = '1s'",
                    ])
                    .to_string(),
                1 => draw.pick(OTHER).to_string(),
                _ => on(draw, &OLD),
            })
        },
        |statements| {
            let mut client = server
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let ran = run_on_server(&mut client, &statements);
            let sql = file(&statements[..ran.statements], "\n");
            let found = rules(&findings(BASELINE, &[&sql]).remove(0));
            let error = ran.error.as_deref();
            prop_assert_eq!(
                found.contains(&Rule::ConcurrentlyInTransaction),
                error == Some("25001"),
                "{:?} {:?} in\n{}",
                error,
                found,
                sql
            );
            if error == Some("55P04") {
                prop_assert!(
                    found.contains(&Rule::EnumValueInTransaction),
                    "{found:?} in\n{sql}"
                );
            }
            if error.is_none() {
                prop_assert_eq!(
                    found.contains(&Rule::MultiTableLock),
                    ran.two_tables,
                    "{:?} in\n{}",
                    found,
                    sql
                );
            }
            Ok(())
        },
    );
}

#[rustfmt::skip]
const HISTORY: &[&str] = &[
    "ALTER TABLE users DROP CONSTRAINT users_pkey CASCADE",
    "ALTER TABLE users DROP COLUMN email CASCADE",
    "ALTER TABLE teams DROP COLUMN id CASCADE",
    "ALTER TABLE teams RENAME TO squads",
    "ALTER TABLE users RENAME TO people",
    "ALTER TABLE users RENAME COLUMN team_id TO squad_id",
    "ALTER TABLE users DROP COLUMN squad_id",
    "ALTER TABLE users DROP CONSTRAINT users_team_id_fkey",
    "ALTER TABLE users RENAME CONSTRAINT users_team_id_fkey TO team",
    "ALTER TABLE users DROP CONSTRAINT team",
    "ALTER TABLE users SET SCHEMA moved",
    "ALTER TABLE events RENAME TO visits",
    "ALTER TABLE events ADD PRIMARY KEY (at)",
    "CREATE TABLE logs (user_id BIGINT REFERENCES users (id), at DATE)",
    "CREATE TABLE seen (at DATE REFERENCES events (at), id BIGINT)",
    "CREATE TABLE \"a.b\" (user_id BIGINT REFERENCES users (id))",
    "CREATE TABLE guests () INHERITS (users)",
    "CREATE TABLE twin (LIKE users INCLUDING ALL)",
    "DROP TABLE users CASCADE",
    "CREATE TABLE users (id BIGINT PRIMARY KEY, team_id BIGINT, email TEXT)",
    "CREATE INDEX ON users (team_id)",
    "CREATE INDEX ON events (kind)",
    "CREATE INDEX users_team ON users (team_id)",
    "DROP INDEX users_team",
    "ALTER INDEX IF EXISTS users_team RENAME TO i",
    "ALTER TABLE users_team RENAME TO i",
    "BEGIN; ALTER TABLE events_old ADD COLUMN u BIGINT REFERENCES users (id); ROLLBACK",
    "ALTER TABLE events_old ADD COLUMN u BIGINT",
    "ALTER TABLE events_old ADD COLUMN IF NOT EXISTS u BIGINT REFERENCES users (id)",
    "CREATE TABLE IF NOT EXISTS logs (user_id BIGINT, at DATE)",
    "DROP INDEX users_email CASCADE",
    "DO $$ BEGIN ALTER TABLE logs DROP CONSTRAINT logs_user_id_fkey; END $$",
    "ALTER SCHEMA moved RENAME TO y",
    "ALTER TABLE users RENAME TO users_old",
    "CREATE TABLE IF NOT EXISTS users (id BIGINT PRIMARY KEY, team_id BIGINT, email TEXT UNIQUE)",
    "ALTER INDEX users_email RENAME TO users_team_id_idx",
    "ALTER TABLE users DROP CONSTRAINT users_email_key",
    "ALTER TABLE users ADD CONSTRAINT users_email_key UNIQUE (email, team_id)",
    "CREATE SCHEMA y CREATE TABLE users (id BIGINT, team_id BIGINT) PARTITION BY RANGE (id)",
    "SET search_path = moved, migration",
    "ALTER TABLE users ADD UNIQUE (email)",
    "ALTER TABLE users ADD EXCLUDE USING btree (email WITH =)",
    "ALTER TABLE users ADD UNIQUE USING INDEX users_email",
];

#[rustfmt::skip]
const FIXABLE: &[&str] = &[
    "DROP INDEX users_email",
    "DROP INDEX users_team",
    "DROP INDEX events_kind_idx",
    "CREATE INDEX i ON users (team_id)",
    "CREATE INDEX i ON visits (at)",
    "CREATE INDEX i ON y.users (team_id)",
    "CREATE INDEX IF NOT EXISTS users_email_key ON users (email)",
    "CREATE INDEX IF NOT EXISTS i ON users (team_id)",
    "CREATE INDEX IF NOT EXISTS users_email_key1 ON users (email)",
    "CREATE INDEX IF NOT EXISTS users_email_excl ON users (email)",
    "CREATE INDEX i ON people (team_id)",
    "CREATE INDEX IF NOT EXISTS users_email ON users (email)",
    "CREATE INDEX IF NOT EXISTS users_team ON users (team_id)",
    "CREATE INDEX IF NOT EXISTS users_team_id_idx ON users (team_id)",
    "CREATE UNIQUE INDEX IF NOT EXISTS twin_email_idx ON twin (email)",
    "ALTER TABLE users ADD CONSTRAINT c CHECK (id > 0)",
    "ALTER TABLE users ADD CONSTRAINT c FOREIGN KEY (team_id) REFERENCES teams (id)",
    "ALTER TABLE visits ADD CONSTRAINT c CHECK (kind <> '')",
    "ALTER TABLE seen ADD CONSTRAINT c CHECK (id > 0)",
];

const COUNTS: &str = "SELECT coalesce(string_agg(n, ',' ORDER BY n), '') FROM (
    SELECT relnamespace::regnamespace || '.' || relname || (xpath('/row/n/text()', query_to_xml(
        'SELECT count(*) AS n FROM ' || oid::regclass, false, true, '')))[1]::text AS n
    FROM pg_class WHERE relkind = 'r'
    AND relnamespace IN (
        SELECT oid FROM pg_namespace WHERE nspname IN ('migration', 'moved', 'y'))) rows";

const FILL: &str = "
    INSERT INTO teams VALUES (1, 'a');
    INSERT INTO users VALUES (1, 1, 'a@b', 'ok', 1);
    INSERT INTO events VALUES ('2025-01-01', 'a');";

fn replay(client: &mut postgres::Client, history: &[String]) -> Vec<String> {
    let reset = "ROLLBACK; DROP SCHEMA IF EXISTS migration, moved, y CASCADE;
        CREATE SCHEMA migration; CREATE SCHEMA moved; SET search_path TO migration";
    client.batch_execute(reset).expect("a fresh schema");
    client.batch_execute(BASELINE).expect("the baseline runs");
    client.batch_execute(FILL).expect("the baseline takes rows");
    let mut ran = Vec::new();
    for statement in history {
        if client.batch_execute(statement).is_ok() {
            ran.push(statement.clone());
        }
        let rows = [
            "INSERT INTO logs VALUES (1, now())",
            "INSERT INTO seen VALUES ('2025-01-01', 1)",
        ];
        for insert in rows {
            let _ = client.batch_execute(insert);
        }
    }
    ran
}

fn counts(client: &mut postgres::Client, history: &[String], sql: &str) -> Option<String> {
    replay(client, history);
    for statement in sql.split_terminator(";\n") {
        client.batch_execute(statement).ok()?;
    }
    let row = client.query_one(COUNTS, &[]).expect("counts rows");
    Some(row.get(0))
}

#[test]
fn server_runs_a_fixed_migration_like_the_original() {
    let Some(server) = SERVER.as_ref() else {
        return eprintln!("server_runs_a_fixed_migration_like_the_original: set SQLTY_PG_DSN");
    };
    let baseline = BASELINE.trim_end();
    check(
        |draw| {
            let mut history = Vec::new();
            for statement in HISTORY {
                if draw.int(0, 11) == 0 {
                    history.push((*statement).to_string());
                }
            }
            (history, draw.pick(FIXABLE).to_string())
        },
        |(history, statement)| {
            let mut client = server
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let history = replay(&mut client, &history);
            let sql = format!("{statement};\n");
            let before = format!("{baseline}\n{}", file(&history, "\n"));
            let mut edits = findings(&before, &[&before, &sql]).remove(1);
            let mut edits: Vec<_> = edits.drain(..).flat_map(|found| found.fix).collect();
            edits.sort_by_key(|(range, _)| (range.start, range.end));
            let mut fixed = sql.clone();
            for (range, text) in edits.into_iter().rev() {
                fixed.replace_range(range, &text);
            }
            if fixed == sql {
                return Ok(());
            }
            let Some(original) = counts(&mut client, &history, &sql) else {
                return Ok(());
            };
            let after = counts(&mut client, &history, &fixed);
            prop_assert_eq!(after, Some(original), "{:?}\n{}", history, fixed);
            Ok(())
        },
    );
}
