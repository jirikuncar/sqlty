//! The fixes of the migration lock rules on line endings, comments and one-query files.

use sqlty_sql::migrations::{check_with, Migration, MigrationTool, Rule};

const BASELINE: &str = "CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);
CREATE TABLE \"order\" (id BIGINT PRIMARY KEY, user_id BIGINT REFERENCES users (id));
CREATE TABLE visits (id BIGINT, at DATE) PARTITION BY RANGE (at);
CREATE INDEX visits_at ON visits (at);
CREATE INDEX users_id ON users (id);";

fn fixed_with(file: Migration, only: Option<Rule>) -> String {
    fixed_after(BASELINE, file, only)
}

fn fixed_after(baseline: &str, file: Migration, only: Option<Rule>) -> String {
    let mut edits: Vec<_> = check_with(baseline, &[file], &[])
        .remove(0)
        .into_iter()
        .filter(|found| only.is_none_or(|rule| rule == found.rule))
        .flat_map(|found| found.fix)
        .collect();
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut fixed = file.sql.to_string();
    for (range, text) in edits.into_iter().rev() {
        fixed.replace_range(range, &text);
    }
    fixed
}

fn fixed(sql: &str) -> String {
    fixed_with(Migration::new(sql), None)
}

fn timed(sql: &str) -> String {
    let file = Migration {
        lock_timeout_max: Some("2s"),
        ..Migration::new(sql)
    };
    fixed_with(file, Some(Rule::MissingLockTimeout))
}

#[test]
fn a_statement_is_added_only_where_it_has_a_line_of_its_own() {
    const ADD: &str = "ALTER TABLE users ADD CONSTRAINT c CHECK (id > 0)";
    const VALID: &str = "ALTER TABLE users VALIDATE CONSTRAINT c;";
    for (sql, expected) in [
        (ADD.to_string(), format!("{ADD} NOT VALID;\n{VALID}")),
        (
            format!("{ADD};\r\n"),
            format!("{ADD} NOT VALID;\r\n{VALID}\r\n"),
        ),
        (
            format!("SELECT 1;\r\n{ADD}"),
            format!("SELECT 1;\r\n{ADD} NOT VALID;\r\n{VALID}"),
        ),
        (
            format!("{ADD}\n;\n"),
            format!("{ADD} NOT VALID\n;\n{VALID}\n"),
        ),
        (
            format!("{ADD} ; -- why"),
            format!("{ADD} NOT VALID ; -- why\n{VALID}"),
        ),
        (format!("{ADD}; /* why */\n"), format!("{ADD}; /* why */\n")),
        (format!("{ADD}; SELECT 1;"), format!("{ADD}; SELECT 1;")),
        (
            format!("SELECT 1; {ADD};"),
            format!("SELECT 1; {ADD} NOT VALID;\n{VALID}"),
        ),
    ] {
        assert_eq!(fixed(&sql), expected, "{sql}");
    }
}

#[test]
fn a_timeout_goes_above_the_comments_of_its_statement() {
    const ADD: &str = "ALTER TABLE users ADD COLUMN bio TEXT;";
    const SET: &str = "SET lock_timeout = '2s';";
    for (above, below) in [
        ("", ""),
        ("-- +goose NO TRANSACTION\n-- +goose Up\n", ""),
        ("-- +goose Up\n", "-- a\n-- b\n"),
        ("-- +migrate Up\n", "-- a\n"),
        ("-- +goose Up\n-- +goose StatementBegin\n", "-- a\n"),
        ("SELECT 1; -- one\n", "  -- a\n"),
        ("SELECT 1; /* one */\n", ""),
        ("/*\n-- a */\n", ""),
        ("-- a\n\n", "-- b\n"),
    ] {
        assert_eq!(
            timed(&format!("{above}{below}{ADD}")),
            format!("{above}{SET}\n{below}{ADD}")
        );
    }
    let crlf = format!("SELECT 1;\r\n{ADD}\r\n");
    assert_eq!(timed(&crlf), format!("SELECT 1;\r\n{SET}\r\n{ADD}\r\n"));
    let first = format!("{ADD}\r\n");
    assert_eq!(timed(&first), format!("{SET}\r\n{first}"));
    let beside = format!("BEGIN; {ADD} COMMIT;");
    assert_eq!(timed(&beside), beside);
}

#[test]
fn a_timeout_the_file_sets_is_lowered() {
    for (set, expected) in [
        ("SET lock_timeout = '1min'", "SET lock_timeout = '2s'"),
        (
            "SET LOCAL lock_timeout TO 3000",
            "SET LOCAL lock_timeout TO '2s'",
        ),
    ] {
        let sql = |set: &str| format!("BEGIN;\n{set};\nLOCK TABLE users;\nCOMMIT;");
        assert_eq!(timed(&sql(set)), sql(expected));
    }
}

#[test]
fn a_maximum_that_turns_the_timeout_off_is_not_written() {
    for max in ["0", "0s", "soon"] {
        let sql = "LOCK TABLE users;";
        let file = Migration {
            lock_timeout_max: Some(max),
            ..Migration::new(sql)
        };
        assert_eq!(fixed_with(file, None), sql);
    }
}

#[test]
fn a_statement_sent_alone_takes_no_second_one_it_cannot_run_with() {
    const INDEX: &str = "CREATE INDEX CONCURRENTLY IF NOT EXISTS i ON users (email);";
    const FIXED: &str =
        "DROP INDEX CONCURRENTLY IF EXISTS i;\nCREATE INDEX CONCURRENTLY i ON users (email);";
    let begin = "-- +goose NO TRANSACTION\n-- +goose Up\n-- +goose StatementBegin\n";
    let end = "\n-- +goose StatementEnd\n";
    let goose = "-- +goose NO TRANSACTION\n-- +goose Up\n";
    let dbmate = "-- migrate:up transaction:false\n";
    for (sql, expected) in [
        (format!("{goose}{INDEX}"), format!("{goose}{FIXED}")),
        (
            format!("{begin}{INDEX}{end}"),
            format!("{begin}{INDEX}{end}"),
        ),
        (format!("{dbmate}{INDEX}"), format!("{dbmate}{INDEX}")),
    ] {
        assert_eq!(fixed(&sql), expected);
    }
    for (sql, expected) in [
        ("VACUUM FULL users;", "VACUUM FULL users;"),
        (
            "LOCK TABLE users;",
            "SET lock_timeout = '2s';\nLOCK TABLE users;",
        ),
    ] {
        let file = Migration {
            lock_timeout_max: Some("2s"),
            tool: Some(MigrationTool::GolangMigrate),
            ..Migration::new(sql)
        };
        assert_eq!(fixed_with(file, None), expected);
    }
}

#[test]
fn names_and_options_are_kept_as_written() {
    for (sql, expected) in [
        (
            "alter table if exists only public . \"users\" add constraint \"C\" check (id in (1, 2)) no inherit, add column a int;",
            "alter table if exists only public . \"users\" add constraint \"C\" check (id in (1, 2)) no inherit not valid, add column a int;\nalter table if exists only public.\"users\" validate constraint \"C\";",
        ),
        (
            "ALTER TABLE users ADD CONSTRAINT a CHECK (id > 0), ADD CONSTRAINT b CHECK (id > 1) NOT VALID, ADD CONSTRAINT c CHECK (id > 2);",
            "ALTER TABLE users ADD CONSTRAINT a CHECK (id > 0) NOT VALID, ADD CONSTRAINT b CHECK (id > 1) NOT VALID, ADD CONSTRAINT c CHECK (id > 2) NOT VALID;\nALTER TABLE users VALIDATE CONSTRAINT a;\nALTER TABLE users VALIDATE CONSTRAINT c;",
        ),
        (
            "ALTER TABLE users ADD CONSTRAINT a CHECK (id > 0) NOT ENFORCED;",
            "ALTER TABLE users ADD CONSTRAINT a CHECK (id > 0) NOT ENFORCED;",
        ),
        (
            "ALTER TABLE \"order\" ADD CONSTRAINT a FOREIGN KEY (id) REFERENCES users (id) NOT ENFORCED;",
            "ALTER TABLE \"order\" ADD CONSTRAINT a FOREIGN KEY (id) REFERENCES users (id) NOT ENFORCED;",
        ),
        (
            "ALTER TABLE users ADD EXCLUDE USING gist (id WITH =);",
            "ALTER TABLE users ADD EXCLUDE USING gist (id WITH =);",
        ),
        (
            "CREATE INDEX CONCURRENTLY IF NOT EXISTS/* i */\"I\" ON ONLY public.users USING btree (email);",
            "DROP INDEX CONCURRENTLY IF EXISTS public.\"I\";\nCREATE INDEX CONCURRENTLY /* i */\"I\" ON ONLY public.users USING btree (email);",
        ),
        ("TRUNCATE nowhere CASCADE;", "TRUNCATE nowhere CASCADE;"),
        ("TRUNCATE users * CASCADE;", "TRUNCATE users *, \"order\";"),
        ("ALTER TABLE users ADD CHECK (id > 0)", "ALTER TABLE users ADD CHECK (id > 0)"),
        (
            "DROP INDEX IF EXISTS users_id RESTRICT;",
            "DROP INDEX CONCURRENTLY IF EXISTS users_id RESTRICT;",
        ),
        ("DROP INDEX IF EXISTS visits_at;", "DROP INDEX IF EXISTS visits_at;"),
        (
            "TRUNCATE users -- all\nCASCADE;",
            "TRUNCATE users, \"order\" -- all\n;",
        ),
        (
            "TRUNCATE users, \"order\" CONTINUE IDENTITY CASCADE;",
            "TRUNCATE users, \"order\" CONTINUE IDENTITY;",
        ),
    ] {
        assert_eq!(fixed(sql), expected);
    }
}

const EMAIL: &str = "ALTER TABLE users ADD UNIQUE (email);";

#[test]
#[rustfmt::skip]
fn a_fix_needs_tables_the_migrations_describe() {
    for (before, sql) in [
        ("ALTER TABLE users DROP CONSTRAINT users_pkey CASCADE;", "TRUNCATE users CASCADE;"),
        ("ALTER TABLE users DROP COLUMN email CASCADE;", "TRUNCATE users CASCADE;"),
        ("ALTER TABLE \"order\" RENAME COLUMN user_id TO u; ALTER TABLE \"order\" DROP COLUMN u;", "TRUNCATE users CASCADE;"),
        ("ALTER TABLE \"order\" DROP CONSTRAINT order_user_id_fkey1;", "TRUNCATE users CASCADE;"),
        ("ALTER TABLE \"order\" SET SCHEMA x;", "TRUNCATE users CASCADE;"),
        ("DROP SCHEMA public CASCADE; CREATE TABLE \"order\" (id INT); CREATE TABLE users (id INT);", "TRUNCATE users CASCADE;"),
        ("CREATE TABLE \"a.b\" (id BIGINT REFERENCES users (id));", "TRUNCATE users CASCADE;"),
        ("CREATE TABLE child () INHERITS (users);", "TRUNCATE users CASCADE;"),
        ("ALTER TABLE child INHERIT users;", "TRUNCATE users CASCADE;"),
        ("CREATE TABLE logs (id BIGINT REFERENCES users (id)) PARTITION BY RANGE (id);", "TRUNCATE users CASCADE;"),
        ("CREATE TABLE n (id INT, u BIGINT); ALTER TABLE n ADD COLUMN IF NOT EXISTS u BIGINT REFERENCES users (id);", "TRUNCATE users CASCADE;"),
        ("CREATE TABLE n (u BIGINT); CREATE TABLE IF NOT EXISTS n (u BIGINT REFERENCES users (id));", "TRUNCATE users CASCADE;"),
        ("BEGIN; ALTER TABLE visits ADD FOREIGN KEY (id) REFERENCES users (id); ROLLBACK;", "TRUNCATE users CASCADE;"),
        ("DROP INDEX uq CASCADE;", "TRUNCATE users CASCADE;"),
        ("DROP DOMAIN dd CASCADE;", "TRUNCATE users CASCADE;"),
        ("DO $$ BEGIN END $$;", "TRUNCATE users CASCADE;"),
        ("ALTER SCHEMA x RENAME TO y;", "TRUNCATE users CASCADE;"),
        ("SET search_path = s, public;", "TRUNCATE users CASCADE;"),
        ("DROP OWNED BY someone;", "TRUNCATE users CASCADE;"),
        ("CREATE TABLE odd (a INT EXCLUDE);", "TRUNCATE users CASCADE;"),
        ("CREATE TABLE x.h (a INT) PARTITION BY RANGE (a); ALTER SCHEMA x RENAME TO y;", "CREATE INDEX q ON y.h (a);"),
        ("CREATE TABLE h (a TEXT) PARTITION BY HASH (a COLLATE \"C\" text_ops);", "CREATE INDEX q ON h (a);"),
        ("CREATE UNIQUE INDEX a ON users (email); ALTER TABLE users ADD CONSTRAINT b UNIQUE USING INDEX a;", "CREATE UNIQUE INDEX IF NOT EXISTS b ON users (email);"),
        ("ALTER TABLE users ADD EXCLUDE USING btree (id WITH =);", "CREATE INDEX IF NOT EXISTS users_id_excl ON users (id);"),
        ("CREATE TABLE n (id INT, EXCLUDE USING btree (id WITH =));", "CREATE INDEX IF NOT EXISTS n_id_excl ON n (id);"),
        ("ALTER TABLE users ADD UNIQUE (email), ADD UNIQUE (email);", "CREATE INDEX IF NOT EXISTS users_email_key1 ON users (email);"),
        ("CREATE INDEX a ON users (email); ALTER INDEX IF EXISTS a RENAME TO b;", "CREATE INDEX IF NOT EXISTS b ON users (email);"),
        ("CREATE INDEX a ON users (email); ALTER TABLE a RENAME TO b;", "CREATE INDEX IF NOT EXISTS b ON users (email);"),
        ("", "CREATE INDEX IF NOT EXISTS visits ON users (email);"),
        ("", "DROP INDEX unknown_at;"),
        ("CREATE INDEX ON visits (id);", "DROP INDEX visits_id_idx;"),
        ("ALTER TABLE visits RENAME TO v;", "DROP INDEX visits_at;"),
        ("ALTER TABLE visits RENAME TO v;", "CREATE INDEX v_id ON v (id);"),
        ("ALTER TABLE visits SET SCHEMA x;", "CREATE INDEX v_id ON x.visits (id);"),
        ("ALTER TABLE visits RENAME TO v;", "ALTER TABLE v ADD CONSTRAINT f FOREIGN KEY (id) REFERENCES users (id);"),
        ("CREATE INDEX ON users (email);", "CREATE INDEX IF NOT EXISTS users_email_idx ON users (email);"),
        ("CREATE INDEX ON users (email); ALTER TABLE users RENAME TO u;", "CREATE INDEX IF NOT EXISTS users_email_idx ON u (email);"),
        ("CREATE INDEX e ON users (email); ALTER TABLE users SET SCHEMA x;", "CREATE INDEX IF NOT EXISTS e ON x.users (email);"),
        ("CREATE TABLE cp (LIKE users INCLUDING ALL);", "CREATE UNIQUE INDEX IF NOT EXISTS cp_email_key ON cp (email);"),
        ("CREATE TABLE v1 PARTITION OF visits DEFAULT;", "CREATE INDEX IF NOT EXISTS v1_at_idx ON v1 (at);"),
        ("CREATE TABLE v1 (id BIGINT, at DATE); ALTER TABLE visits ATTACH PARTITION v1 DEFAULT;", "CREATE INDEX IF NOT EXISTS v1_at_idx ON v1 (at);"),
        ("", "CREATE INDEX IF NOT EXISTS U&\"\\0062x\" ON users (email);"),
    ] {
        let baseline = format!("{BASELINE}\n{EMAIL}\n{before}");
        assert_eq!(fixed_after(&baseline, Migration::new(sql), None), sql, "after {before}");
        let file = format!("{before}\n{sql}");
        let after = fixed_after(&format!("{BASELINE}\n{EMAIL}"), Migration::new(&file), None);
        assert!(after.ends_with(&format!("\n{sql}")), "{after}");
    }
}

#[test]
fn a_dropped_table_is_not_truncated() {
    let baseline = format!("{BASELINE}\nDROP TABLE \"order\";");
    let file = Migration::new("TRUNCATE users CASCADE;");
    assert_eq!(fixed_after(&baseline, file, None), "TRUNCATE users;");
}

#[test]
fn an_index_that_can_have_its_file_alone_gets_no_timeout() {
    let sql = "CREATE INDEX IF NOT EXISTS i ON users (email);";
    let file = Migration {
        lock_timeout_max: Some("2s"),
        tool: Some(MigrationTool::GolangMigrate),
        ..Migration::new(sql)
    };
    assert_eq!(fixed_with(file, None), sql);
}

#[test]
fn files_of_the_baseline_do_not_count_twice() {
    let old = Migration::new(BASELINE);
    let sql = "TRUNCATE users CASCADE;\nCREATE INDEX IF NOT EXISTS i ON users (email);";
    let found = check_with(BASELINE, &[old, Migration::new(sql)], &[]);
    assert!(found[1]
        .iter()
        .all(|found| !found.fix.is_empty() || found.rule == Rule::MissingLockTimeout));
    assert_eq!(
        found[1]
            .iter()
            .filter(|found| !found.fix.is_empty())
            .count(),
        2
    );
}
