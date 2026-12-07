//! The indexes a schema creates, as the query rules that read them see them.

use sqlty_sql::analyzer;
use sqlty_sql::diagnostics::Rule;

fn reported(dialect: &str, schema: &str, sql: &str) -> Vec<Rule> {
    let schema = analyzer::load_schema_with_skipped(schema, dialect).0;
    let (_, found) = analyzer::analyze_with_diagnostics(sql, dialect, Some(&schema));
    found
        .into_iter()
        .map(|found| found.rule)
        .filter(|rule| matches!(rule, Rule::LeadingWildcardLike | Rule::UnindexedOrJoin))
        .collect()
}

const USERS: &str = "CREATE TABLE users (id INT PRIMARY KEY, name TEXT, email TEXT);";
const LIKE: &str = "SELECT id FROM users WHERE name LIKE '%a'";

#[rustfmt::skip]
const LIKES: &[(&str, &str, bool)] = &[
    ("postgres", "CREATE INDEX users_name ON users (name);", true),
    ("postgres", "CREATE INDEX nowhere_a ON nowhere (a); CREATE INDEX users_name ON users (name);", true),
    ("postgres", "CREATE INDEX users_name ON users USING btree (name DESC);", true),
    ("postgres", "CREATE INDEX users_name ON users USING hash (name);", true),
    ("postgres", "CREATE INDEX users_name ON users (name) WHERE id > 0;", true),
    ("postgres", "ALTER TABLE users ADD CONSTRAINT users_name UNIQUE (name);", true),
    ("postgres", "ALTER TABLE users RENAME COLUMN email TO name_old; ALTER TABLE users RENAME COLUMN name TO email; ALTER TABLE users RENAME COLUMN name_old TO name; CREATE INDEX users_email ON users (email);", false),
    ("postgres", "CREATE INDEX users_email ON users (email); ALTER TABLE users RENAME COLUMN email TO mail; ALTER TABLE users RENAME COLUMN name TO email; ALTER TABLE users RENAME COLUMN mail TO name;", true),
    ("postgres", "CREATE INDEX users_name ON users (name); DROP INDEX users_name;", false),
    ("postgres", "CREATE INDEX users_name ON users (name); DROP INDEX IF EXISTS public.users_name;", false),
    ("postgres", "CREATE INDEX users_name ON users (name); ALTER TABLE users DROP COLUMN name; ALTER TABLE users ADD COLUMN name TEXT;", false),
    ("postgres", "CREATE INDEX users_name ON users (name); CREATE INDEX users_name_trgm ON users USING gin (name gin_trgm_ops);", false),
    ("postgres", "CREATE INDEX users_name ON users (name); CREATE INDEX users_lower ON users USING gist (lower(name) gist_trgm_ops);", false),
    ("postgres", "CREATE INDEX users_lower ON users (lower(name));", false),
    ("postgres", "CREATE INDEX users_name ON users (name); CREATE INDEX users_lower ON users (lower(name));", true),
    ("postgres", "CREATE INDEX users_name ON users (name); CREATE INDEX users_mail ON users USING gin (to_tsvector('english', email));", true),
    ("postgres", "CREATE INDEX users_name ON users (name); CREATE INDEX users_both ON users USING gin (to_tsvector('english', name || email)); ALTER TABLE users DROP COLUMN email;", true),
    ("postgres", "CREATE INDEX users_name ON users (name); CREATE INDEX users_both ON users USING gin (to_tsvector('english', name || email)); ALTER TABLE users RENAME COLUMN email TO mail;", false),
    ("postgres", "CREATE VIEW named AS SELECT name FROM users; CREATE INDEX users_name ON users (name); ALTER INDEX users_name RENAME TO users_by_name; DROP INDEX users_by_name;", false),
    ("postgres", "CREATE INDEX users_name ON users (name); ALTER INDEX users_name RENAME TO users_by_name; DROP INDEX users_name;", true),
    ("postgres", "CREATE INDEX users_name ON users (name); ALTER TABLE users DROP CONSTRAINT IF EXISTS users_name;", true),
    ("postgres", "CREATE INDEX users_both ON users (email, name);", false),
    ("postgres", "CREATE INDEX users_name ON users (name) WHERE email IS NOT NULL; ALTER TABLE users DROP COLUMN email;", false),
    ("postgres", "CREATE INDEX users_name ON users (name) WHERE email IS NOT NULL; ALTER TABLE users RENAME COLUMN email TO mail; ALTER TABLE users DROP COLUMN mail;", false),
    ("mysql", "CREATE INDEX users_name ON users (name);", false),
    ("sqlite", "CREATE INDEX users_name ON users (name);", false),
    ("duckdb", "CREATE INDEX users_name ON users (name);", false),
];

#[test]
fn a_leading_wildcard_is_reported_on_a_column_only_ordered_indexes_lead() {
    let failures: Vec<String> = LIKES
        .iter()
        .filter(|&&(dialect, ddl, expected)| {
            let found = reported(dialect, &format!("{USERS}{ddl}"), LIKE);
            found.contains(&Rule::LeadingWildcardLike) != expected
        })
        .map(|(dialect, ddl, expected)| format!("{dialect} {ddl}: expected {expected}"))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[rustfmt::skip]
const PATTERNS: &[(&str, bool)] = &[
    ("SELECT id FROM users WHERE name ILIKE '_a'", true),
    ("SELECT id FROM users WHERE name LIKE ('%' || 'a')", true),
    ("SELECT id FROM users WHERE name LIKE '%a'::text", true),
    ("SELECT id FROM users WHERE name LIKE 'a%'", false),
    ("SELECT id FROM users WHERE name NOT LIKE '%a'", false),
    ("SELECT id FROM users WHERE name LIKE $1", false),
    ("SELECT id FROM users WHERE 'x' LIKE '%a'", false),
    ("SELECT id FROM users WHERE name LIKE email", false),
    ("SELECT name FROM named WHERE name LIKE '%a'", false),
    ("SELECT id FROM users WHERE name LIKE E'%a'", true),
    ("SELECT id FROM users WHERE name LIKE $$%a$$", true),
    ("SELECT id FROM users WHERE name LIKE '%a' ESCAPE '!'", false),
    ("SELECT id FROM users WHERE name LIKE '%a' AND email = 'x'", true),
    ("SELECT id FROM users WHERE name LIKE '%a' AND id = 1", false),
    ("SELECT id FROM users WHERE name LIKE '%a' AND id IN (SELECT 1)", false),
    ("SELECT id FROM users WHERE name LIKE '%a' OR email = 'x'", false),
    ("SELECT u.id FROM users u JOIN users v ON u.id = v.id WHERE u.name LIKE '%a'", false),
    ("SELECT id FROM users, named WHERE users.name LIKE '%a'", false),
    ("SELECT id FROM users WHERE id IN (SELECT id FROM users WHERE name LIKE '%a')", true),
    ("WITH found AS (SELECT id FROM users WHERE name LIKE '%a') SELECT id FROM found", true),
    ("SELECT id FROM (SELECT id FROM users WHERE name LIKE '%a') found", true),
    ("SELECT id FROM users WHERE EXISTS (SELECT 1 FROM users WHERE name LIKE '%a')", true),
];

#[test]
fn only_a_pattern_that_starts_with_a_wildcard_is_reported() {
    let schema = format!("{USERS}CREATE INDEX users_name ON users (name); CREATE VIEW named AS SELECT name FROM users;");
    let failures: Vec<&str> = PATTERNS
        .iter()
        .filter(|&&(sql, expected)| {
            reported("postgres", &schema, sql).contains(&Rule::LeadingWildcardLike) != expected
        })
        .map(|(sql, _)| *sql)
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn a_mysql_drop_index_forgets_the_index() {
    let schema = format!(
        "{USERS}CREATE INDEX users_name ON users (name); ALTER TABLE users DROP INDEX users_name;"
    );
    let schema = analyzer::load_schema_with_skipped(&schema, "mysql").0;
    let (_, found) = analyzer::analyze_with_diagnostics(LIKE, "postgres", Some(&schema));
    assert!(found
        .iter()
        .all(|found| found.rule != Rule::LeadingWildcardLike));
}

const ORDERS: &str = "CREATE TABLE users (id INT PRIMARY KEY, name TEXT); CREATE TABLE orders (id INT PRIMARY KEY, user_id INT, ref TEXT);";

#[rustfmt::skip]
const JOINS: &[(&str, &str, bool)] = &[
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref", false),
    ("CREATE INDEX ON users (name);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref", false),
    ("CREATE INDEX ON users (name);", "SELECT u.id FROM users u LEFT JOIN orders o ON u.id = o.user_id OR u.name = o.ref", true),
    ("CREATE INDEX ON users (name);", "SELECT u.id FROM orders o LEFT JOIN users u ON u.id = o.user_id OR u.name = o.ref", false),
    ("CREATE INDEX ON users (name);", "SELECT u.id FROM users u RIGHT JOIN orders o ON u.id = o.user_id OR u.name = o.ref", false),
    ("CREATE INDEX ON users (name);", "SELECT u.id FROM orders o RIGHT JOIN users u ON u.id = o.user_id OR u.name = o.ref", true),
    ("", "SELECT u.id FROM users u FULL JOIN orders o ON u.id = o.user_id OR u.name = o.ref", false),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.id AND (u.id = o.user_id OR u.name = o.ref)", false),
    ("", "SELECT u.id FROM users u JOIN orders o ON (u.id = o.user_id OR u.name = o.ref) AND u.id > 1", true),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = (SELECT 'a')", false),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id", false),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (id, ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref <> u.name", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR lower(o.ref) = u.name", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref >= u.name", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders USING hash (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref = u.name", false),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders USING gin (ref gin_trgm_ops);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref = u.name", false),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders USING gin (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref = u.name", true),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR u.id = o.user_id", false),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR (o.ref = u.name AND o.id > 1)", false),
    ("CREATE INDEX ON orders (user_id);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref IS NULL", true),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id + o.id = 3 AND (u.id = o.user_id OR u.name = o.ref)", true),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.id JOIN orders p ON u.id = o.user_id AND (p.id = u.id OR p.ref = u.name)", true),
    ("", "SELECT u.id FROM users u JOIN orders o ON (u.id = o.user_id OR (u.name = o.ref))", true),
    ("CREATE INDEX ON users (name);", "SELECT users.id FROM users LEFT JOIN orders ON users.id = orders.user_id OR users.name = orders.ref", true),
    ("CREATE VIEW refs AS SELECT id, ref FROM orders;", "SELECT u.id FROM users u JOIN refs r ON u.id = r.id OR u.name = r.ref", false),
    ("", "SELECT u.id FROM orders o LEFT JOIN (SELECT id, name FROM users) u ON u.id = o.user_id OR u.name = o.ref", false),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = 1 OR u.name = 'a'", false),
    ("", "SELECT u.id FROM users u JOIN nowhere n ON u.id = n.a OR u.name = n.b", false),
    ("", "WITH n AS (SELECT 1 AS a, 'x' AS b) SELECT u.id FROM users u JOIN n ON u.id = n.a OR u.name = n.b", false),
    ("", "SELECT u.id FROM users u JOIN orders o USING (id)", false),
    ("", "SELECT id FROM users WHERE EXISTS (SELECT 1 FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref)", true),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref WHERE u.id = o.id", false),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref WHERE u.id = 1", false),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref WHERE u.name = 'a'", true),
    ("", "SELECT u.id FROM users u JOIN orders o ON true WHERE u.id = o.user_id OR u.name = o.ref", true),
    ("CREATE INDEX ON users (name);", "SELECT u.id FROM users u LEFT JOIN orders o ON u.id = o.user_id OR u.name = o.ref WHERE o.id = u.id", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref IN (u.name, 'x')", false),
    ("CREATE INDEX ON orders (user_id);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref IN (u.name, 'x')", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref NOT IN (u.name)", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref IS NULL", false),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders USING hash (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref IS NULL", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (lower(ref));", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR (lower(o.ref) IS NULL AND o.ref = u.name)", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR o.ref || u.name = o.ref", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (lower(ref));", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR lower(o.ref) = u.name", false),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (lower(ref));", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR upper(o.ref) || o.id = u.name", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders USING gin (to_tsvector('simple', ref));", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR lower(o.ref) = u.name", true),
    ("CREATE INDEX ON orders (user_id); CREATE INDEX ON orders (id, lower(ref));", "SELECT u.id FROM users u JOIN orders o ON u.id = o.user_id OR lower(o.ref) = u.name", true),
    ("CREATE INDEX ON orders (ref);", "SELECT u.id FROM users u JOIN orders o ON (u.id = o.user_id OR u.name = o.ref) AND (o.id = u.id OR o.ref = u.name)", false),
    ("", "SELECT u.id FROM users u JOIN orders o ON (u.id = o.user_id OR u.name = o.ref) AND (o.id = u.id OR o.ref = u.name)", true),
    ("", "SELECT u.id FROM users u JOIN orders o ON u.id = o.id JOIN orders p ON p.id > u.id AND (u.id = o.user_id OR u.name = o.ref)", false),
];

#[test]
fn an_or_join_is_reported_when_no_inner_side_has_an_index_for_every_branch() {
    let failures: Vec<String> = JOINS
        .iter()
        .filter(|&&(ddl, sql, expected)| {
            let found = reported("postgres", &format!("{ORDERS}{ddl}"), sql);
            found.contains(&Rule::UnindexedOrJoin) != expected
        })
        .map(|(ddl, sql, expected)| format!("{ddl} {sql}: expected {expected}"))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn an_or_join_is_judged_on_postgresql_only() {
    let sql = JOINS[0].1;
    for dialect in ["mysql", "sqlite", "duckdb"] {
        assert_eq!(reported(dialect, ORDERS, sql), [], "{dialect}");
    }
}

#[rustfmt::skip]
const KEYS: &[(&str, bool)] = &[
    ("SELECT a FROM t WHERE b LIKE '%x'", true),
    ("SELECT a FROM t WHERE a LIKE '%x'", false),
    ("SELECT u.id FROM users u JOIN t ON t.b = u.name OR t.b = u.email", false),
    ("SELECT u.id FROM users u JOIN t ON t.a = u.name OR t.a = u.email", true),
];

#[test]
fn a_composite_primary_key_is_led_by_its_first_declared_column() {
    let schema = format!("{USERS}CREATE TABLE t (a TEXT, b TEXT, PRIMARY KEY (b, a));");
    let failures: Vec<&str> = KEYS
        .iter()
        .filter(|&&(sql, expected)| !reported("postgres", &schema, sql).is_empty() != expected)
        .map(|(sql, _)| *sql)
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn a_schema_qualified_drop_index_forgets_only_that_schema_index() {
    let schema = "CREATE SCHEMA s1; CREATE SCHEMA s2; CREATE TABLE s1.t (id INT, name TEXT); CREATE TABLE s2.t (id INT, name TEXT); CREATE INDEX i ON s1.t (name); CREATE INDEX i ON s2.t (name); DROP INDEX s1.i;";
    let like = |table: &str| {
        reported(
            "postgres",
            schema,
            &format!("SELECT id FROM {table} WHERE name LIKE '%a'"),
        )
    };
    assert_eq!(
        (like("s1.t"), like("s2.t")),
        (vec![], vec![Rule::LeadingWildcardLike])
    );
}
