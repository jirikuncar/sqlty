//! What each database rejects as the target of ON CONFLICT.

use sqlty_sql::analyzer;
use sqlty_sql::diagnostics::Rule;

type Case = (&'static str, &'static [&'static str]);

const SCHEMA_0: &str = r#"
CREATE TABLE users (id INT PRIMARY KEY, email TEXT UNIQUE, org INT, name TEXT, slug TEXT, deleted BOOLEAN);
ALTER TABLE users ADD CONSTRAINT users_org_name UNIQUE (org, name);
CREATE UNIQUE INDEX users_slug ON users (slug) WHERE deleted IS NULL;
CREATE UNIQUE INDEX users_lower ON users (lower(name));
CREATE INDEX users_name ON users (name);
"#;

const SCHEMA_1: &str = r#"
CREATE TABLE t (id INT);
DO $$ BEGIN ALTER TABLE t ADD COLUMN note TEXT; END $$;
"#;

const SCHEMA_2: &str = r#"
CREATE TABLE dumped (id INT NOT NULL, code TEXT NOT NULL, old TEXT, ref TEXT);
ALTER TABLE ONLY dumped ADD CONSTRAINT dumped_pkey PRIMARY KEY (id);
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS dumped_code ON public.dumped USING btree (code) INCLUDE (ref) WITH (fillfactor = 70);
CREATE UNIQUE INDEX dumped_old ON dumped (old);
DROP INDEX dumped_old;
ALTER TABLE dumped RENAME COLUMN code TO sku;
CREATE UNIQUE INDEX dumped_ref ON dumped (ref) NULLS NOT DISTINCT;
ALTER TABLE dumped ADD COLUMN serial TEXT UNIQUE;
ALTER TABLE dumped ADD COLUMN tag TEXT;
CREATE UNIQUE INDEX dumped_tag ON dumped (tag COLLATE "C");
"#;

const SCHEMA_3: &str = r#"
CREATE TABLE parent (id INT, day DATE, UNIQUE (id, day)) PARTITION BY RANGE (day);
CREATE TABLE part PARTITION OF parent FOR VALUES FROM ('2026-01-01') TO ('2027-01-01');
CREATE TABLE copied (LIKE parent INCLUDING ALL);
CREATE TABLE dropped (id INT, UNIQUE (id));
ALTER TABLE dropped DROP CONSTRAINT dropped_something;
CREATE TABLE operators (id INT, name TEXT);
CREATE UNIQUE INDEX operators_name ON operators (name text_pattern_ops NULLS FIRST, (id + ));
CREATE TABLE only_index (id INT);
CREATE UNIQUE INDEX only_index_id ON ONLY only_index (id);
CREATE TABLE attached (id INT, day DATE);
ALTER TABLE parent ATTACH PARTITION attached FOR VALUES FROM ('2027-01-01') TO ('2028-01-01');
CREATE TABLE blocked (id INT, day DATE);
DO $$ BEGIN ALTER TABLE blocked ADD CONSTRAINT blocked_id UNIQUE (id); EXCEPTION WHEN duplicate_object THEN NULL; END $$;
CREATE TABLE excluded_range (id INT UNIQUE, during TSRANGE, EXCLUDE USING gist (during WITH &&) WHERE (id > 0));
CREATE TABLE altered (id INT);
ALTER TABLE altered ADD CONSTRAINT altered_id UNIQUE (id) USING INDEX TABLESPACE fast;
CREATE VIEW seen AS SELECT id, day FROM parent;
"#;

const SCHEMA_4: &str = r#"
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT UNIQUE, name TEXT, slug TEXT, code TEXT);
CREATE UNIQUE INDEX users_slug ON users (slug) WHERE name IS NULL;
CREATE UNIQUE INDEX users_code ON users ('code');
CREATE UNIQUE INDEX users_constant ON users (1);
"#;

const SCHEMA_5: &str = r#"
CREATE TABLE t (id INT, a INT);
ALTER TABLE t ADD PRIMARY KEY (id);
"#;

#[rustfmt::skip]
const GROUPS: &[(&str, &str, &[Case])] = &[
    ("postgres", SCHEMA_0, &[
        ("INSERT INTO users (id, name) VALUES (1, 'a') ON CONFLICT (name) DO NOTHING", &["PostgreSQL rejects `ON CONFLICT (name)`: `users` has no unique index on exactly these columns"]),
        ("INSERT INTO users (id, org) VALUES (1, 2) ON CONFLICT (org) DO UPDATE SET name = 'b'", &["PostgreSQL rejects `ON CONFLICT (org)`: `users` has no unique index on exactly these columns"]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (id, email) DO NOTHING", &["PostgreSQL rejects `ON CONFLICT (id, email)`: `users` has no unique index on exactly these columns"]),
        ("INSERT INTO users (id, slug) VALUES (1, 'a') ON CONFLICT (slug) DO NOTHING", &["PostgreSQL rejects `ON CONFLICT (slug)`: the unique index of `users` on these columns is partial, so the target must repeat its `WHERE`"]),
        ("INSERT INTO users (id, name) VALUES (1, 'a') ON CONFLICT (name) WHERE deleted IS NULL DO NOTHING", &["PostgreSQL rejects `ON CONFLICT (name)`: `users` has no unique index on exactly these columns"]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (nope) DO NOTHING", &[]),
        ("WITH made AS (INSERT INTO users (id, org) VALUES (1, 2) ON CONFLICT (org) DO NOTHING RETURNING id) SELECT id FROM made", &["PostgreSQL rejects `ON CONFLICT (org)`: `users` has no unique index on exactly these columns"]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (id) DO NOTHING", &[]),
        ("INSERT INTO users AS u (id) VALUES (1) ON CONFLICT (EMAIL) DO UPDATE SET name = u.name", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (name, org) DO NOTHING", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (id, id) DO NOTHING", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (slug) WHERE deleted IS NULL DO NOTHING", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT ON CONSTRAINT users_org_name DO NOTHING", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT DO NOTHING", &[]),
    ]),
    ("postgres", SCHEMA_1, &[
        ("INSERT INTO t (id) VALUES (1) ON CONFLICT (id) DO NOTHING", &["PostgreSQL rejects `ON CONFLICT (id)`: `t` has no unique index on exactly these columns"]),
        ("INSERT INTO t (id) VALUES (1) ON CONFLICT DO UPDATE SET id = 2", &["PostgreSQL rejects `ON CONFLICT DO UPDATE` without the columns or constraint that conflict"]),
    ]),
    ("postgres", SCHEMA_2, &[
        ("INSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (old) DO NOTHING", &["PostgreSQL rejects `ON CONFLICT (old)`: `dumped` has no unique index on exactly these columns"]),
        ("INSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (id) DO NOTHING", &[]),
        ("INSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (sku) DO NOTHING", &[]),
        ("INSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (ref) DO NOTHING", &[]),
        ("INSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (serial) DO NOTHING", &[]),
        ("INSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (tag) DO NOTHING", &[]),
    ]),
    ("postgres", SCHEMA_3, &[
        ("INSERT INTO part (id, day) VALUES (1, '2026-02-01') ON CONFLICT (id, day) DO NOTHING", &[]),
        ("INSERT INTO copied (id, day) VALUES (1, '2026-02-01') ON CONFLICT (id, day) DO NOTHING", &[]),
        ("INSERT INTO dropped (id) VALUES (1) ON CONFLICT (id) DO NOTHING", &[]),
        ("INSERT INTO operators (id) VALUES (1) ON CONFLICT (name) DO NOTHING", &[]),
        ("INSERT INTO seen (id, day) VALUES (1, '2026-02-01') ON CONFLICT (id, day) DO NOTHING", &[]),
        ("INSERT INTO only_index (id) VALUES (1) ON CONFLICT (id) DO NOTHING", &[]),
        ("INSERT INTO attached (id) VALUES (1) ON CONFLICT (id, day) DO NOTHING", &[]),
        ("INSERT INTO excluded_range (id) VALUES (1) ON CONFLICT (id) DO NOTHING", &[]),
        ("INSERT INTO altered (id) VALUES (1) ON CONFLICT (id) DO NOTHING", &[]),
        ("INSERT INTO blocked (id) VALUES (1) ON CONFLICT (id) DO NOTHING", &[]),
        ("INSERT INTO elsewhere (id) VALUES (1) ON CONFLICT (id) DO NOTHING", &[]),
    ]),
    ("sqlite", SCHEMA_4, &[
        ("INSERT INTO users (id, name) VALUES (1, 'a') ON CONFLICT (name) DO NOTHING", &["SQLite rejects `ON CONFLICT (name)`: `users` has no unique index on exactly these columns"]),
        ("INSERT INTO users (id, slug) VALUES (1, 'a') ON CONFLICT (slug) DO NOTHING", &["SQLite rejects `ON CONFLICT (slug)`: the unique index of `users` on these columns is partial, so the target must repeat its `WHERE`"]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (id) DO UPDATE SET name = 'b'", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (email) DO NOTHING", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (slug) WHERE name IS NULL DO NOTHING", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT DO UPDATE SET name = 'b'", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (rowid) DO NOTHING", &[]),
        ("INSERT INTO users (id) VALUES (1) ON CONFLICT (code) DO NOTHING", &[]),
    ]),
    ("duckdb", SCHEMA_5, &[
        ("INSERT INTO t (id) VALUES (1) ON CONFLICT (id) DO NOTHING", &[]),
    ]),
];

#[test]
fn each_target_needs_a_unique_index() {
    for &(dialect, ddl, cases) in GROUPS {
        let schema = analyzer::load_schema_with_skipped(ddl, dialect).0;
        for &(sql, expected) in cases {
            let (_, found) = analyzer::analyze_with_diagnostics(sql, dialect, Some(&schema));
            let rejected = found.iter().filter(|d| d.rule == Rule::RejectedQuery);
            let messages: Vec<&str> = rejected.map(|d| d.message.as_ref()).collect();
            assert_eq!(messages, expected, "{dialect}: {sql}");
        }
    }
}
