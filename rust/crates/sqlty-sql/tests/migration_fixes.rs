//! The fixes of the migration lock rules on line endings, comments and one-query files.

use sqlty_sql::migrations::{check_with, Migration, MigrationTool, Rule};

const BASELINE: &str = "CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);
CREATE TABLE \"order\" (id BIGINT PRIMARY KEY, user_id BIGINT REFERENCES users (id));
CREATE TABLE visits (id BIGINT, at DATE) PARTITION BY RANGE (at);
CREATE INDEX visits_at ON visits (at);";

fn fixed_with(file: Migration, only: Option<Rule>) -> String {
    let mut edits: Vec<_> = check_with(BASELINE, &[file], &[])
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
            "DROP INDEX IF EXISTS i RESTRICT;",
            "DROP INDEX CONCURRENTLY IF EXISTS i RESTRICT;",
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
