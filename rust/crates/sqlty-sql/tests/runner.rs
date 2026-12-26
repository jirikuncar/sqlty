//! `migrations::check_with` on files a migration tool runs: which of them PostgreSQL refuses.

use sqlty_sql::migrations::{check_with, Migration, MigrationTool, Rule};

const BASELINE: &str = "CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);";
const INDEX: &str = "CREATE INDEX CONCURRENTLY i ON users (email);";

fn refused(tool: Option<MigrationTool>, sql: &str) -> bool {
    let file = Migration {
        tool,
        ..Migration::new(sql)
    };
    check_with(BASELINE, &[file], &[])
        .remove(0)
        .iter()
        .any(|found| found.rule == Rule::ConcurrentlyInTransaction)
}

#[test]
fn goose_and_dbmate_markers_pick_the_way() {
    let set = "SET lock_timeout = '1s';";
    for (sql, expected) in [
        (format!("-- +goose Up\n{INDEX}"), true),
        (format!("-- +goose up\r\n{set}\r\n{INDEX}\r\n"), true),
        (format!("--+goose Up\n{INDEX}\n-- +goose Down\n"), true),
        (format!(" -- +goose Up\n{INDEX}\n"), false),
        (format!("-- +goose Up +goose Up\n{INDEX}\n"), false),
        (format!("-- +goose Down\n{INDEX}\n"), false),
        (format!("-- +goose Up\n-- +goose NO TRANSACTION\n{INDEX}\n"), false),
        (format!(" -- +goose NO TRANSACTION\n-- +goose Up\n{INDEX}\n"), true),
        (format!("-- +goose Up\n$$\n-- +goose NO TRANSACTION\n$$;\n{INDEX}\n"), false),
        (
            format!("-- +goose Up\n-- +goose StatementBegin\nDO $$ BEGIN PERFORM 1; END $$;\n-- +goose StatementEnd\n{INDEX}\n"),
            true,
        ),
        (format!("-- +goose NO TRANSACTION\n-- +goose Up\n{set} {INDEX}\n"), true),
        (format!("-- +goose NO TRANSACTION\n-- +goose Up\n{set} -- a ;b\n{INDEX}\n"), false),
        (format!("-- +goose NO TRANSACTION\n-- +goose Up\n{set} SELECT 1;\n{INDEX}\n"), false),
        (format!("-- +goose NO TRANSACTION\n-- +goose Up\nBEGIN;\n{set} SELECT 1;\n{INDEX}\nCOMMIT;"), true),
        (
            format!("-- +goose NO TRANSACTION\n-- +goose Up\n-- +goose StatementBegin\n{set}\n{INDEX}\n-- +goose StatementEnd\n"),
            true,
        ),
        (
            format!("-- +goose NO TRANSACTION\n-- +goose Up\n-- +goose statementbegin\n{set}\n-- +goose statementend\n{INDEX}\n"),
            false,
        ),
        (format!("-- +goose NO TRANSACTION\n-- +goose Up\nBEGIN;\nCOMMIT; {INDEX}\n"), true),
        (format!("-- +goose NO TRANSACTION\n-- +goose Up\nBEGIN; {set}\nCOMMIT;\n{INDEX}\n"), false),
        (format!("-- +goose NO TRANSACTION\n-- +goose Up\nBEGIN; {set}\nROLLBACK; {set}\n{INDEX}\n"), false),
        (format!("-- +goose Up\nCOMMIT; {INDEX}\n"), true),
        (format!("-- +goose Up\n{set} {set}\nCOMMIT;\n{INDEX}\n"), false),
        (format!("-- migrate:up\n{INDEX}\n-- migrate:down\n"), true),
        (format!("-- +goose Up\nCOMMIT;\n{INDEX}"), false),
        (format!("-- migrate:up\nCOMMIT;\n{INDEX}"), true),
        (format!("-- migrate:up transaction:false\r\n{INDEX}\r\n-- migrate:down\r\n"), false),
        (format!("-- migrate:up transaction:false\n{INDEX} -- alone\n;"), false),
        (format!("-- migrate:up transaction:false\n{set}\n{INDEX}"), true),
        (format!("-- migrate:up transaction:false\n{INDEX}\nCOMMIT;"), true),
        (format!("-- migrate:up transaction:FALSE\n{INDEX}"), true),
        (format!("-- migrate:up\n{INDEX}\n-- migrate:down transaction:false\n"), true),
        (format!("-- migrate:up\n-- migrate:down\n{INDEX}"), false),
        (format!("-- migrate:down\n{INDEX}"), false),
        (
            format!("-- migrate:up\n{set}\n-- migrate:down\n-- migrate:up transaction:false\n{INDEX}"),
            false,
        ),
        (
            format!("-- migrate:up transaction:false\n{set}\n-- migrate:down\n-- migrate:up\n{INDEX}"),
            true,
        ),
        (format!("-- +goose Up\n-- migrate:up transaction:false\n{INDEX}"), true),
        (format!("-- migrate:up\n-- +goose Up\n-- +goose NO TRANSACTION\n{INDEX}"), true),
    ] {
        assert_eq!(refused(None, &sql), expected, "{sql:?}");
    }
}

#[test]
fn sqlx_and_golang_migrate_run_a_file_as_they_send_it() {
    let sqlx = Some(MigrationTool::Sqlx);
    let golang = Some(MigrationTool::GolangMigrate);
    let off = "-- no-transaction\n";
    for (tool, sql, expected) in [
        (sqlx, INDEX.to_string(), true),
        (golang, INDEX.to_string(), false),
        (golang, format!("{INDEX};\n-- done"), false),
        (golang, format!("SELECT 1;\n{INDEX}"), true),
        (golang, format!("BEGIN;\nCOMMIT;\n{INDEX}"), true),
        (golang, format!("BEGIN;\nROLLBACK;\n{INDEX}"), true),
        (sqlx, format!("{off}{INDEX}"), false),
        (sqlx, format!("{off}SELECT 1;\n{INDEX}"), true),
        (sqlx, format!("\n{off}{INDEX}"), true),
        (sqlx, format!("--no-transaction\n{INDEX}"), true),
        (sqlx, format!("COMMIT;\n{INDEX}"), true),
        (sqlx, format!("BEGIN;\n{INDEX}"), true),
        (sqlx, format!("SAVEPOINT a;\nRELEASE a;\n{INDEX}"), true),
        (sqlx, format!("ROLLBACK;\n{INDEX}"), true),
        (
            sqlx,
            format!("-- +goose NO TRANSACTION\n-- +goose Up\n{INDEX}"),
            false,
        ),
        (None, format!("SELECT 1;\n{INDEX}"), false),
    ] {
        assert_eq!(refused(tool, &sql), expected, "{sql:?}");
    }
}

#[test]
fn comments_in_megabytes_leave_one_statement() {
    let comments = "-- a comment line of a migration\n".repeat(300_000);
    let sql = format!("-- migrate:up transaction:false\n{comments}{INDEX}\n");
    assert!(!refused(None, &sql));
}

#[test]
fn a_key_dropped_in_a_tool_transaction_is_reported_at_its_end() {
    let drop = "ALTER TABLE users DROP CONSTRAINT users_pkey;";
    let rules = |sql: &str| -> Vec<Rule> {
        check_with(BASELINE, &[Migration::new(sql)], &[])
            .remove(0)
            .iter()
            .map(|found| found.rule)
            .filter(|rule| *rule == Rule::DropPrimaryKey)
            .collect()
    };
    let add = "ALTER TABLE users ADD PRIMARY KEY (id);";
    assert_eq!(rules(&format!("-- +goose Up\n{drop}\n{add}")), []);
    let sections = format!("-- migrate:up\n{drop}\n-- migrate:down\n-- migrate:up\n{add}");
    assert_eq!(rules(&sections), [Rule::DropPrimaryKey]);
}

#[test]
fn a_tool_transaction_is_split_at_the_next_migration() {
    let baseline = "CREATE TABLE users (id BIGINT PRIMARY KEY, team_id BIGINT);
        CREATE TABLE teams (id BIGINT PRIMARY KEY);
        CREATE TYPE mood AS ENUM ('ok');
        CREATE TABLE moods (mood mood);";
    let sql = "SET lock_timeout = '1s';
        ALTER TYPE mood ADD VALUE 'sad';
        INSERT INTO moods (mood) VALUES ('sad') ON CONFLICT DO NOTHING;
        ALTER TABLE moods ADD COLUMN note TEXT;
        ALTER TABLE users ADD CONSTRAINT team FOREIGN KEY (team_id) REFERENCES teams (id) NOT VALID;
        ALTER TABLE users VALIDATE CONSTRAINT team;
        UPDATE users SET team_id = 1;";
    let advice = |tool| -> Vec<(Rule, bool)> {
        let file = Migration {
            tool,
            ..Migration::new(sql)
        };
        check_with(baseline, &[file], &[])
            .remove(0)
            .into_iter()
            .filter(|found| found.rule != Rule::UnbatchedBackfill)
            .map(|found| (found.rule, found.message.contains("COMMIT")))
            .collect()
    };
    let rules = [
        Rule::EnumValueInTransaction,
        Rule::MultiTableLock,
        Rule::ConstraintScan,
        Rule::LockedBackfill,
    ];
    assert_eq!(advice(None), []);
    for tool in MigrationTool::NAMES.map(MigrationTool::parse) {
        assert_eq!(advice(tool), rules.map(|rule| (rule, false)));
    }
    assert_eq!(MigrationTool::parse("goose"), None);
}
