//! `rejected-migration`: the statements of a migration PostgreSQL refuses.

use sqlty_sql::migrations::{check, Rule};

const BASELINE: &str = "CREATE TYPE mood AS ENUM ('ok', 'sad');\n\
    CREATE TABLE plans (id BIGINT PRIMARY KEY, code TEXT CONSTRAINT plans_code UNIQUE, name TEXT);\n\
    CREATE TABLE uses (id SERIAL, plan BIGINT REFERENCES plans, code TEXT CONSTRAINT uses_code \
    REFERENCES plans (code), tags TEXT[], mood mood, moods mood[], size SMALLSERIAL, big BIGSERIAL);\n\
    CREATE TABLE tree (id BIGINT PRIMARY KEY, up BIGINT REFERENCES tree (id));\n\
    CREATE VIEW names AS SELECT name FROM plans;\n\
    CREATE VIEW every AS SELECT * FROM names;";

fn refused(migrations: &[&str]) -> Vec<String> {
    check(BASELINE, migrations)
        .into_iter()
        .flatten()
        .filter(|finding| finding.rule == Rule::RejectedMigration)
        .map(|finding| finding.message)
        .collect()
}

#[rustfmt::skip]
#[test]
fn a_blocked_statement_names_what_blocks_it() {
    let one = "; drop the foreign key first, or add `CASCADE` to drop it too";
    let many = "; drop them first, or add `CASCADE` to drop them too";
    for (migration, blocked, reason) in [
        ("ALTER TABLE plans DROP COLUMN name", "drop `name` of `plans`", format!("view `names` reads it, and 1 more object depends on it{many}")),
        ("ALTER TABLE plans DROP COLUMN code", "drop `code` of `plans`", format!("foreign key `uses_code` of `uses` references it{one}")),
        ("CREATE VIEW both AS SELECT names.name FROM names, every; DROP VIEW names", "drop `names`", format!("view `every` reads it, and 1 more object depends on it{many}")),
        ("DROP TABLE plans", "drop `plans`", format!("foreign key `uses_plan_fkey` of `uses` references it, and 3 more objects depend on it{many}")),
        ("DROP VIEW names", "drop `names`", "view `every` reads it; drop or replace the view first, or add `CASCADE` to drop it too".to_string()),
        ("CREATE MATERIALIZED VIEW m AS SELECT up FROM tree; ALTER TABLE tree DROP COLUMN up", "drop `up` of `tree`", "materialized view `m` reads it; drop the view first, or add `CASCADE` to drop it too".to_string()),
        ("ALTER TABLE plans ALTER COLUMN name TYPE VARCHAR", "change the type of `name` of `plans`", "view `names` reads it, and 1 more object depends on it; drop them first and create them again after".to_string()),
        ("DROP VIEW every; ALTER TABLE plans ALTER COLUMN name TYPE VARCHAR", "change the type of `name` of `plans`", "view `names` reads it; drop the view first and create it again after".to_string()),
        ("CREATE TABLE more (a BIGINT REFERENCES tree, b BIGINT CONSTRAINT more_a_fkey REFERENCES tree); ALTER TABLE more DROP CONSTRAINT more_a_fkey; DROP TABLE tree", "drop `tree`", format!("a foreign key of `more` references it{one}")),
        ("CREATE SCHEMA crm; SET search_path = crm; CREATE TABLE t (id INT); CREATE VIEW v AS SELECT id FROM t; DROP TABLE t", "drop `crm.t`", "view `crm.v` reads it; drop or replace the view first, or add `CASCADE` to drop it too".to_string()),
    ] {
        let expected = format!("PostgreSQL refuses to {blocked}: {reason}");
        assert_eq!(refused(&[migration]), [expected], "{migration}");
    }
}

#[rustfmt::skip]
#[test]
fn a_dependent_that_is_gone_or_unknown_blocks_nothing() {
    for migration in [
        "DROP VIEW names, every; ALTER TABLE plans DROP COLUMN name",
        "DROP VIEW names CASCADE; ALTER TABLE plans DROP COLUMN name",
        "ALTER TABLE plans DROP COLUMN name CASCADE; DROP VIEW IF EXISTS every",
        "DROP TABLE plans CASCADE; CREATE TABLE plans (id BIGINT); DROP TABLE plans",
        "ALTER TABLE plans DROP CONSTRAINT plans_code CASCADE; ALTER TABLE plans DROP COLUMN code",
        "ALTER TABLE plans DROP CONSTRAINT plans_pkey CASCADE; ALTER TABLE plans DROP COLUMN id",
        "ALTER TABLE uses DROP CONSTRAINT uses_code CASCADE; ALTER TABLE plans DROP COLUMN code",
        "ALTER TABLE missing DROP CONSTRAINT missing_pkey CASCADE; ALTER TABLE missing DROP COLUMN id",
        "DO $$ BEGIN DROP VIEW names CASCADE; END $$; ALTER TABLE plans DROP COLUMN name",
        "CREATE FUNCTION f() RETURNS INT LANGUAGE sql AS 'SELECT 1'; DROP FUNCTION f CASCADE; ALTER TABLE plans DROP COLUMN name",
        "DROP TABLE tree",
        "ALTER TABLE tree DROP COLUMN up",
        "ALTER TABLE plans ALTER COLUMN name SET DEFAULT ''; ALTER TABLE tree DROP COLUMN up",
        "ALTER TABLE plans DROP COLUMN missing",
        "ALTER TABLE plans ALTER COLUMN name TYPE VARCHAR, DROP COLUMN name CASCADE",
        "DO $$ BEGIN ALTER TABLE uses ALTER COLUMN code TYPE INTEGER USING 1; END $$; ALTER TABLE uses ALTER COLUMN code TYPE BIGINT",
        "CREATE VIEW grouped AS SELECT id, name FROM plans GROUP BY id; DROP VIEW names, every; ALTER TABLE plans DROP CONSTRAINT plans_pkey CASCADE; ALTER TABLE plans DROP COLUMN name",
        "CREATE TABLE p (id INT, up BIGINT) PARTITION BY RANGE (id); CREATE TABLE p1 PARTITION OF p FOR VALUES FROM (1) TO (9); ALTER TABLE p1 ADD FOREIGN KEY (up) REFERENCES tree; DROP TABLE p; DROP TABLE tree",
        "CREATE TABLE p (id INT, up BIGINT) PARTITION BY RANGE (id); CREATE TABLE p1 (id INT, up BIGINT REFERENCES tree); ALTER TABLE p ATTACH PARTITION p1 FOR VALUES FROM (1) TO (9); DROP TABLE p; DROP TABLE tree",
        "ALTER TABLE missing ATTACH PARTITION uses DEFAULT; ALTER TABLE uses OWNER TO admin; DROP TABLE tree",
        "CREATE SCHEMA s; ALTER TABLE plans SET SCHEMA s; CREATE TABLE plans (id BIGINT PRIMARY KEY); DROP TABLE plans",
        "CREATE SCHEMA s; ALTER VIEW every SET SCHEMA s; DROP VIEW names",
        "ALTER TABLE names RENAME COLUMN name TO title; DROP VIEW names",
        "CREATE VIEW guessed AS SELECT id FROM uses JOIN missing ON true; ALTER TABLE uses DROP COLUMN id",
    ] {
        assert_eq!(refused(&[migration]), [""; 0], "{migration}");
    }
}

#[rustfmt::skip]
#[test]
fn a_dependent_follows_a_rename() {
    for (migration, reason) in [
        ("ALTER TABLE uses RENAME CONSTRAINT uses_code TO by_code; ALTER TABLE plans DROP COLUMN code", "foreign key `by_code` of `uses`"),
        ("ALTER TABLE plans RENAME COLUMN code TO slug; ALTER TABLE plans DROP COLUMN slug", "foreign key `uses_code` of `uses`"),
        ("ALTER TABLE plans RENAME TO offers; ALTER TABLE offers DROP COLUMN name", "view `names`"),
        ("ALTER TABLE plans RENAME COLUMN name TO title; ALTER TABLE plans DROP COLUMN title", "view `names`"),
        ("ALTER TABLE plans RENAME COLUMN id TO plan; ALTER TABLE plans DROP COLUMN name", "view `names`"),
        ("ALTER TABLE uses RENAME TO used; ALTER TABLE plans DROP COLUMN code", "foreign key `uses_code` of `used`"),
    ] {
        let found = refused(&[migration]);
        assert!(matches!(&found[..], [message] if message.contains(reason)), "{migration}: {found:?}");
    }
}

#[rustfmt::skip]
#[test]
fn a_type_change_needs_a_cast() {
    let using = |using: &str| format!("no cast does it automatically; add `USING {using}`");
    let missing = "no cast does it; add a `USING` expression that converts it";
    for (column, new, expected) in [
        ("code", "INTEGER", Some(using("code::INTEGER"))),
        ("code", "TEXT[]", Some(using("code::TEXT[]"))),
        ("tags", "INTEGER", Some(missing.to_string())),
        ("tags", "INTEGER[]", Some(using("tags::INTEGER[]"))),
        ("tags", "TEXT", None),
        ("id", "BOOLEAN", Some(using("id::BOOLEAN") + " and drop the column's default first")),
        ("id", "BIGINT", None),
        ("size", "INTEGER", None),
        ("big", "INTEGER", None),
        ("mood", "INTEGER", Some(missing.to_string())),
        ("mood", "TEXT", None),
        ("mood", "mood", None),
        ("mood", "feeling", Some(using("mood::TEXT::feeling"))),
        ("moods", "feeling[]", Some(using("moods::TEXT::feeling[]"))),
        ("mood", "quantity", None),
        ("mood", "unknown_type", None),
        ("code", "INTEGER USING code::INTEGER", None),
    ] {
        let migration = format!(
            "CREATE TYPE feeling AS ENUM ('ok'); CREATE DOMAIN quantity AS INTEGER;\n\
             ALTER TABLE uses ALTER COLUMN {column} TYPE {new}"
        );
        let found = refused(&[&migration]);
        let fixes: Vec<&str> = found.iter().filter_map(|m| Some(m.split_once(": ")?.1)).collect();
        assert_eq!(fixes, Vec::from_iter(expected.as_deref()), "{column} {new}");
    }
}

#[test]
fn a_renamed_enum_stays_the_type_of_its_columns() {
    let replaced = "ALTER TYPE mood RENAME TO mood_old; CREATE TYPE mood AS ENUM ('ok');\n\
        ALTER TABLE uses ALTER COLUMN mood TYPE mood; ALTER TABLE uses ALTER COLUMN moods TYPE mood[];\n\
        ALTER TABLE uses ALTER COLUMN moods TYPE mood_old[]; ALTER TYPE missing RENAME TO other;";
    let old = |column: &str, array: &str| {
        format!(
            "PostgreSQL refuses to change `{column}` of `uses` from mood_old{array} to mood{array}: \
             no cast does it automatically; add `USING {column}::TEXT::mood{array}`"
        )
    };
    let found = refused(&[replaced]);
    assert_eq!(found[..2], [old("mood", ""), old("moods", "[]")]);
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn a_created_cast_and_an_earlier_file_count() {
    let cast = "CREATE CAST (text AS boolean) WITH INOUT AS ASSIGNMENT";
    let change = "ALTER TABLE uses ALTER COLUMN code TYPE BOOLEAN";
    assert_eq!(refused(&[change]).len(), 1);
    assert_eq!(refused(&[cast, change]), [""; 0]);
    let view = "CREATE VIEW codes AS SELECT code FROM uses";
    let drop = "ALTER TABLE uses DROP COLUMN code";
    assert_eq!(refused(&[view, drop]).len(), 1);
}

#[test]
fn a_statement_of_the_baseline_runs_once() {
    let first = "CREATE TABLE plans (id BIGINT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS uses (plan BIGINT);
        ALTER TABLE uses ADD FOREIGN KEY (plan) REFERENCES plans (id);";
    let judged = |new: &str| -> Vec<String> {
        let found = check(first, &[first, new]).into_iter().flatten();
        let refused = found.filter(|finding| finding.rule == Rule::RejectedMigration);
        refused.map(|finding| finding.message).collect()
    };
    let freed = "ALTER TABLE uses DROP CONSTRAINT uses_plan_fkey; DROP TABLE plans;";
    assert_eq!(judged(freed), [""; 0]);
    let one = "PostgreSQL refuses to drop `plans`: foreign key `uses_plan_fkey` of `uses` \
        references it; drop the foreign key first, or add `CASCADE` to drop it too";
    assert_eq!(judged("DROP TABLE plans;"), [one]);
}

#[test]
fn a_down_section_drops_nothing() {
    let first = "-- +goose Up\nCREATE TABLE t (id INT);\nCREATE VIEW v AS SELECT id FROM t;\n\
        -- +goose Down\nDROP VIEW v;\nDROP TABLE t;\n";
    let second = "-- +goose Up\nALTER TABLE t DROP COLUMN id;\n-- +goose Down\nDROP TABLE t;\n";
    let found = check(first, &[first, second]).into_iter().flatten();
    let refused = found.filter(|finding| finding.rule == Rule::RejectedMigration);
    assert_eq!(refused.count(), 1);
}

#[test]
fn past_the_schema_limit_nothing_is_reported() {
    let columns: Vec<String> = (0..1600).map(|i| format!("c{i} TEXT")).collect();
    let wide = format!("CREATE TABLE wide ({});", columns.join(", "));
    let refused_drop = "ALTER TABLE plans DROP COLUMN name;";
    let rewrites = "ALTER TABLE wide ALTER COLUMN c0 SET NOT NULL;".repeat(3000);
    assert_eq!(refused(&[&wide, refused_drop]).len(), 1);
    assert_eq!(refused(&[&wide, &rewrites, refused_drop]), [""; 0]);
}

#[test]
fn dependents_past_a_hundred_are_not_counted() {
    let views = |n: usize| -> String {
        let view = |i| format!("CREATE VIEW v{i} AS SELECT up FROM tree;");
        (0..n).map(view).collect()
    };
    for (n, count) in [
        (99, "98 more objects"),
        (100, "many more objects"),
        (150, "many more objects"),
    ] {
        let found = refused(&[&views(n), "ALTER TABLE tree DROP COLUMN up"]);
        let counted = format!("view `v0` reads it, and {count} depend on it");
        assert!(
            matches!(&found[..], [message] if message.contains(&counted)),
            "{n}: {found:?}"
        );
    }
}
