//! Completion through `analyzer::complete` and the catalog lookups it reads.

use sqlty_sql::analyzer::{self, ColumnOf, Columns, RelationRef, Schema, SchemaData};

fn load(sql: &str, dialect: &str) -> Schema {
    analyzer::load_schema_with_skipped(sql, dialect).0
}

fn columns(catalog: &SchemaData, prefix: &str, limit: usize) -> Vec<String> {
    catalog
        .columns_with_prefix(prefix, limit)
        .iter()
        .map(|found| {
            let name = match found.column {
                ColumnOf::Table(column) => &column.ident,
                ColumnOf::View(column) => &column.name,
            };
            match (found.qualified, found.relation.schema) {
                (true, Some(schema)) => format!("{name}:{schema}.{}", found.relation.name),
                _ => format!("{name}:{}", found.relation.name),
            }
        })
        .collect()
}

fn complete(sql: &str, catalog: &SchemaData, dialect: &str) -> Vec<String> {
    let cursor = sql.find('|').unwrap_or_default();
    let sql = sql.replacen('|', "", 1);
    analyzer::complete(&sql, cursor, dialect, Some(catalog), 50)
        .candidates
        .iter()
        .map(|c| {
            format!(
                "{}:{:?}:{}",
                c.label,
                c.kind,
                c.detail.as_deref().unwrap_or("")
            )
        })
        .collect()
}

#[test]
fn columns_by_prefix_list_the_schema_before_system_catalogs() {
    let catalog = load(
        "CREATE SCHEMA other; CREATE TABLE users (id INT, name TEXT);
        CREATE TABLE other.orders (id INT, nav TEXT); CREATE VIEW names AS SELECT name FROM users;
        CREATE TABLE gone (LIKE missing);",
        "postgres",
    );
    let found = columns(&catalog, "NA", 20);
    assert_eq!(found[..3], ["name:names", "name:users", "nav:other.orders"]);
    assert!(
        found[3..]
            .iter()
            .all(|c| c.contains(":pg_catalog.") || c.contains(":information_schema.")),
        "{found:?}"
    );
    assert!(columns(&catalog, "\"NA", 20).is_empty());
    assert_eq!(columns(&catalog, "na", 2), ["name:names", "name:users"]);
}

#[test]
fn columns_by_prefix_fold_as_the_dialect_does() {
    let catalog = load(r#"CREATE TABLE t ("Kind" TEXT, kin INT);"#, "postgres");
    assert_eq!(columns(&catalog, "\"Ki", 5), [r#""Kind":t"#]);
    for dialect in ["mysql", "sqlite", "duckdb"] {
        let catalog = load(
            "CREATE TABLE Users (Name TEXT); CREATE TABLE b (name_2 INT);
            CREATE VIEW V AS SELECT Name AS FullName FROM Users;",
            dialect,
        );
        assert_eq!(
            columns(&catalog, "NA", 5),
            ["Name:users", "name_2:b"],
            "{dialect}"
        );
        assert_eq!(columns(&catalog, "fu", 5), ["FullName:v"], "{dialect}");
    }
}

#[test]
fn a_column_without_from_completes_from_every_relation() {
    let catalog = load(
        "CREATE SCHEMA other; CREATE TABLE users (id INT, name TEXT NOT NULL);
        CREATE TABLE orders (id INT, user_id INT); CREATE TABLE other.notes (nav INT);
        CREATE VIEW totals AS SELECT user_id AS owner_id, count(*) AS total FROM orders GROUP BY 1;",
        "postgres",
    );
    let pg = |sql: &str| complete(sql, &catalog, "postgres");
    assert_eq!(pg("SELECT owner_|"), ["owner_id:Column:totals"]);
    let found = pg("SELECT na|");
    assert_eq!(found[..2], ["name:Column:users", "nav:Column:other.notes"]);
    assert!(found[2..].iter().all(|c| c.contains(":pg_catalog.")
        || c.contains(":information_schema.")
        || c.contains(":Function:")));
    assert_eq!(pg("SELECT id, user_|")[..1], ["user_id:Column:orders"]);
    assert_eq!(pg("SELECT 1 WHERE user_|")[..1], ["user_id:Column:orders"]);
    assert_eq!(pg("SELECT us| FROM"), pg("SELECT us|"));
    assert_eq!(
        pg("SELECT * FROM users WHERE id IN (SELECT user_|)"),
        Vec::<String>::new()
    );
    assert!(
        pg("SELECT user_| FROM users").is_empty(),
        "a FROM keeps the scope's columns"
    );
    assert!(
        pg("SELECT user_| FROM missing").is_empty(),
        "even an unknown one"
    );
    assert!(
        pg("SELECT u.user_|").is_empty(),
        "a qualifier names a relation"
    );
    assert!(
        !pg("SELECT |").iter().any(|c| c.contains(":Column:")),
        "nothing typed"
    );
    assert_eq!(
        pg("SELECT | FROM users, (SELECT 1 AS x)")[..3],
        [
            "users.id:Column:users",
            "users.name:Column:users",
            "x:Column:"
        ]
    );
}

#[test]
fn from_ranks_the_relations_that_have_the_selected_columns() {
    let catalog = load(
        "CREATE SCHEMA other;
        CREATE TABLE accounts (id INT, email TEXT);
        CREATE TABLE users (id INT, email TEXT, created_at DATE);
        CREATE TABLE events (id INT, created_at DATE);
        CREATE VIEW signups AS SELECT email, created_at FROM users;
        CREATE TABLE other.people (email TEXT, created_at DATE);
        CREATE TABLE zoo (n INT);",
        "postgres",
    );
    let pg = |sql: &str| -> Vec<String> {
        complete(sql, &catalog, "postgres")
            .into_iter()
            .filter(|c| !c.ends_with(":pg_catalog") && !c.contains(":Function:"))
            .collect()
    };
    let ranked = [
        "signups:View:public",
        "users:Table:public",
        "accounts:Table:public",
        "events:Table:public",
        "zoo:Table:public",
    ];
    assert_eq!(pg("SELECT email, created_at FROM |"), ranked);
    assert_eq!(
        pg("SELECT u.email, lower(created_at::text) AS e FROM |"),
        ranked
    );
    assert_eq!(
        pg("SELECT email, created_at, FROM |"),
        ranked,
        "half written"
    );
    assert_eq!(pg("SELECT DISTINCT email e, created_at FROM |"), ranked);
    assert_eq!(
        pg("SELECT email, created_at FROM u|"),
        ["users:Table:public"]
    );
    assert_eq!(
        pg("SELECT n FROM | WHERE"),
        [
            "zoo:Table:public",
            "accounts:Table:public",
            "events:Table:public",
            "signups:View:public",
            "users:Table:public"
        ]
    );
    assert_eq!(
        pg("SELECT nope, 1, * FROM |")[0],
        "accounts:Table:public",
        "no column known: by name"
    );
    assert_eq!(
        pg("SELECT email FROM users JOIN |")[0],
        "accounts:Table:public",
        "JOIN keeps the prefix list"
    );
    let found = complete("SELECT email FROM |", &catalog, "postgres");
    assert_eq!(found[..2], ["accounts:Table:public", "signups:View:public"]);
    let found = pg("WITH recent AS (SELECT 1) SELECT id FROM |");
    assert!(found.contains(&"recent:Cte:".to_string()), "{found:?}");
    assert_eq!(
        pg("SELECT (SELECT max(id) FROM zoo) AS m, n FROM |")[0],
        "zoo:Table:public"
    );
    assert_eq!(
        pg("SELECT EXTRACT(year FROM created_at) FROM |")[0],
        "events:Table:public"
    );
    assert_eq!(
        pg("UPDATE zoo SET n = 1 FROM |")[0],
        "accounts:Table:public",
        "no SELECT list: by name"
    );
    let functions = complete("SELECT id FROM generate_s|", &catalog, "postgres");
    assert!(
        functions[0].starts_with("generate_series:Function:"),
        "{functions:?}"
    );
}

#[test]
fn columns_and_ctes_match_by_subsequence() {
    let catalog = load(
        "CREATE TABLE orders (id INT, user_id INT, uid_legacy INT, status TEXT, used_at DATE);
        CREATE TABLE users (id INT);",
        "postgres",
    );
    let pg = |sql: &str| -> Vec<String> {
        complete(sql, &catalog, "postgres")
            .into_iter()
            .filter(|c| !c.contains(":Function:"))
            .collect()
    };
    assert_eq!(
        pg("SELECT uid| FROM orders"),
        ["uid_legacy:Column:orders", "user_id:Column:orders"]
    );
    assert_eq!(pg("SELECT u_i| FROM orders"), ["user_id:Column:orders"]);
    assert_eq!(
        pg("SELECT usd| FROM orders"),
        ["used_at:Column:orders", "user_id:Column:orders"],
        "word starts before other subsequences"
    );
    assert_eq!(pg("SELECT UID| FROM orders")[1], "user_id:Column:orders");
    assert_eq!(
        pg("SELECT u_i| FROM orders, (SELECT 1 AS ua_xi) s"),
        ["user_id:Column:orders", "ua_xi:Column:s"]
    );
    assert_eq!(
        pg("SELECT d| FROM orders"),
        [
            "DISTINCT:Keyword:",
            "DISTINCT ON (…):Keyword:DISTINCT ON (${1})"
        ],
        "the first letter starts a word"
    );
    assert_eq!(
        pg("WITH recent_orders AS (SELECT 1) SELECT * FROM ro|"),
        ["recent_orders:Cte:"]
    );
    assert!(pg("SELECT * FROM ur|").is_empty(), "tables match by prefix");
    let quoted = load(r#"CREATE TABLE t ("Kind" TEXT, kin INT);"#, "postgres");
    let labels: Vec<String> = complete(r#"SELECT "Ki| FROM t"#, &quoted, "postgres");
    assert_eq!(
        labels,
        [r#""Kind":Column:t"#],
        "a quoted word keeps its case"
    );
}

#[test]
fn a_cut_list_is_incomplete() {
    let catalog = load("CREATE TABLE t (b_ax INT, a_xy INT, ax INT);", "postgres");
    let found = analyzer::complete("SELECT ax FROM t", 9, "postgres", Some(&catalog), 2);
    let labels: Vec<_> = found.candidates.iter().map(|c| c.label.as_str()).collect();
    assert_eq!((labels, found.incomplete), (vec!["ax", "a_xy"], true));
}

#[test]
fn keywords_fit_the_clause_and_the_dialect() {
    const STATEMENTS: [&str; 5] = [
        "SELECT … FROM …",
        "WITH … AS (…)",
        "INSERT INTO … VALUES (…)",
        "UPDATE … SET …",
        "DELETE FROM … WHERE …",
    ];
    const TAIL: [&str; 6] = [
        "HAVING",
        "ORDER BY",
        "LIMIT",
        "UNION",
        "EXCEPT",
        "INTERSECT",
    ];
    let after_from = [
        &[
            "WHERE",
            "JOIN",
            "LEFT JOIN",
            "INNER JOIN",
            "CROSS JOIN",
            "GROUP BY",
        ][..],
        &TAIL,
    ]
    .concat();
    let catalog = load("CREATE TABLE users (id INT, name TEXT)", "postgres");
    let keywords = |sql: &str, dialect: &str| -> Vec<String> {
        complete(sql, &catalog, dialect)
            .into_iter()
            .filter(|c| c.contains(":Keyword:"))
            .map(|c| c.split(':').next().unwrap_or_default().to_string())
            .collect()
    };
    #[rustfmt::skip]
    let cases: &[(&str, &str, &[&str])] = &[
        ("|", "postgres", &STATEMENTS),
        ("SELECT 1; |", "postgres", &STATEMENTS),
        ("up|", "postgres", &["UPDATE … SET …"]),
        ("SELECT id FROM users WHERE id IN (|", "postgres", &["SELECT … FROM …"]),
        ("SELECT |", "postgres", &["DISTINCT", "DISTINCT ON (…)"]),
        ("SELECT |", "mysql", &["DISTINCT"]),
        ("SELECT id FROM users UNION |", "postgres", &["ALL", "DISTINCT", "SELECT … FROM …"]),
        ("SELECT id FROM users UNION ALL |", "postgres", &["SELECT … FROM …"]),
        ("SELECT id FROM users GROUP |", "postgres", &["BY"]),
        ("SELECT id FROM users LEFT |", "postgres", &["JOIN"]),
        ("SELECT id |", "postgres", &["FROM"]),
        ("SELECT * FROM users |", "postgres", &after_from),
        ("SELECT * FROM users u JOIN users v |", "postgres", &[&["ON", "USING"][..], &after_from].concat()),
        ("DELETE FROM users |", "postgres", &["WHERE", "RETURNING"]),
        ("DELETE FROM users |", "mysql", &["WHERE"]),
        ("UPDATE users SET name = 'a' FROM users u |", "postgres", &["JOIN", "WHERE", "RETURNING"]),
        ("DELETE FROM users WHERE id = 1 |", "postgres", &["RETURNING"]),
        ("DELETE FROM users WHERE id = ? |", "mysql", &[]),
        ("SELECT id FROM users WHERE name = 'a' |", "postgres", &[&["GROUP BY"][..], &TAIL].concat()),
        ("SELECT id FROM users WHERE id = 1 |", "duckdb", &["GROUP BY", "HAVING", "QUALIFY", "ORDER BY", "LIMIT", "UNION", "EXCEPT", "INTERSECT"]),
        ("SELECT id FROM users GROUP BY id |", "postgres", &TAIL),
        ("SELECT id FROM users GROUP BY id HAVING count(*) > 1 |", "postgres", &TAIL[1..]),
        ("SELECT id FROM users QUALIFY id > 1 |", "duckdb", &TAIL[1..]),
        ("SELECT id FROM users ORDER BY id |", "postgres", &["ASC", "DESC", "LIMIT"]),
        ("SELECT id FROM users ORDER BY id DESC |", "postgres", &["LIMIT"]),
        ("SELECT id FROM users LIMIT 1 |", "postgres", &["OFFSET"]),
        ("UPDATE users |", "postgres", &["SET"]),
        ("UPDATE users SET id = 1 |", "postgres", &["WHERE", "RETURNING", "FROM"]),
        ("UPDATE users SET id = 1 |", "mysql", &["WHERE"]),
        ("INSERT INTO users |", "postgres", &["VALUES (…)", "SELECT … FROM …"]),
        ("INSERT INTO users VALUES (1) |", "postgres", &["RETURNING", "ON CONFLICT"]),
        ("INSERT INTO users VALUES (1) |", "mysql", &["ON DUPLICATE KEY UPDATE"]),
        ("WITH t AS (SELECT 1) |", "postgres", &["SELECT … FROM …", "INSERT INTO … VALUES (…)", "UPDATE … SET …", "DELETE FROM … WHERE …"]),
        ("SELECT EXTRACT(YEAR FROM id |", "postgres", &[]),
        ("SELECT CASE WHEN id = 1 THEN |", "postgres", &[]),
        ("SELECT id FROM users -- |", "postgres", &[]),
        ("SELECT id FROM users LIMIT 1 OFFSET 2 |", "postgres", &[]),
        ("SELECT id FROM users PARTITION BY id |", "postgres", &[]),
        ("id |", "postgres", &[]),
        ("DELETE FROM users USING users u |", "postgres", &["WHERE", "RETURNING"]),
        ("UPDATE users SET id = 1 FROM users u JOIN users v ON u.id = v.id |", "postgres", &["JOIN", "WHERE", "RETURNING"]),
    ];
    for (sql, dialect, expected) in cases {
        assert_eq!(keywords(sql, dialect), *expected, "{dialect}: {sql}");
    }
    let sql = "SELECT DISTINCT id FROM users";
    assert_eq!(
        analyzer::hover(sql, 10, "postgres", Some(&catalog)),
        None,
        "a keyword names nothing"
    );
}

#[test]
fn order_by_keys_carry_the_type_of_their_select_item() {
    let catalog = load(
        "CREATE TABLE orders (user_id INT NOT NULL, total INT)",
        "postgres",
    );
    let sql = "SELECT user_id, SUM(total) AS spent FROM orders ORDER BY ";
    let typed: Vec<_> = analyzer::complete(sql, sql.len(), "postgres", Some(&catalog), 3)
        .candidates
        .into_iter()
        .map(|c| (c.label, c.sql_type, c.nullable))
        .collect();
    assert_eq!(
        typed,
        [
            ("spent".into(), Some("BIGINT".into()), Some(true)),
            ("1".into(), Some("INT".into()), Some(false)),
            ("2".into(), Some("BIGINT".into()), Some(true)),
        ]
    );
}

#[test]
fn order_by_and_group_by_keys_name_results() {
    let catalog = load(
        "CREATE TABLE users (id INT NOT NULL, name TEXT NOT NULL, email TEXT)",
        "postgres",
    );
    let results = |sql: &str| -> Vec<String> {
        complete(sql, &catalog, "postgres")
            .into_iter()
            .filter(|c| c.contains(":Result:"))
            .collect()
    };
    let hovered = |sql: &str| {
        let cursor = sql.find('|').unwrap_or_default();
        let sql = sql.replacen('|', "", 1);
        analyzer::hover(&sql, cursor, "postgres", Some(&catalog)).map(|found| found.contents)
    };
    assert_eq!(
        results("SELECT id, name FROM users UNION SELECT id, email FROM users ORDER BY |"),
        [
            "id:Result:id",
            "name:Result:name",
            "1:Result:id",
            "2:Result:name"
        ]
    );
    assert_eq!(
        results("SELECT *, name AS n FROM users ORDER BY |"),
        [
            "n:Result:n",
            "1:Result:id",
            "2:Result:name",
            "3:Result:email",
            "4:Result:n"
        ]
    );
    assert_eq!(
        results("SELECT nope(id) AS x, name who FROM users ORDER BY |"),
        [
            "x:Result:nope(id) AS x",
            "who:Result:name who",
            "1:Result:nope(id) AS x",
            "2:Result:name who"
        ]
    );
    assert!(results("SELECT id AS x FROM users ORDER BY id + |").is_empty());
    assert_eq!(
        hovered("SELECT id, name FROM users ORDER BY |2"),
        Some("Result column `name`: `str` (`TEXT`)".to_string())
    );
    assert_eq!(
        hovered("SELECT *, name AS n FROM users ORDER BY |n DESC"),
        Some("Result column `n`: `str` (`TEXT`)".to_string())
    );
    assert_eq!(hovered("SELECT id FROM users ORDER BY |1 + 0"), None);
    assert_eq!(hovered("SELECT id FROM users ORDER BY |3"), None);
    assert_eq!(
        hovered("SELECT nope(id) AS x FROM users ORDER BY |x"),
        Some("Result column `x`".to_string())
    );
    assert_eq!(
        hovered("SELECT name AS id FROM users GROUP BY |id"),
        Some("Column `id` of `users`: `INT NOT NULL`".to_string())
    );
}

#[test]
fn strings_complete_to_the_values_of_their_column() {
    let catalog = load(
        "CREATE TYPE mood AS ENUM ('fine', 'it''s ok');\
         CREATE TABLE days (id INT, mood mood, n INT CHECK (n IN (1, 2)), note TEXT)",
        "postgres",
    );
    let values = |sql: &str| complete(sql, &catalog, "postgres");
    assert_eq!(
        values("SELECT id FROM days WHERE mood = '|"),
        ["fine:Value:", "it''s ok:Value:"]
    );
    assert_eq!(
        values("SELECT id FROM days WHERE mood IN ('fine', 'it''|"),
        ["it''s ok:Value:"]
    );
    assert_eq!(
        values("SELECT id FROM days WHERE (mood = '|') AND id = 1"),
        ["fine:Value:", "it''s ok:Value:"]
    );
    for sql in [
        "SELECT id FROM days WHERE mood IN ('|'",
        "SELECT id FROM days WHERE mood = '|' AND",
        "INSERT INTO days (id, mood) VALUES (1, '|'",
    ] {
        assert_eq!(values(sql), ["fine:Value:", "it''s ok:Value:"], "{sql}");
    }
    assert!(values("SELECT id FROM days WHERE n = '|").is_empty());
    assert!(values("SELECT id FROM days WHERE note = '|").is_empty());
    assert!(values("SELECT '|").is_empty());
    assert!(values("SELECT id FROM days /* '|").is_empty());
    let sql = "SELECT id FROM days WHERE mood = '";
    let found = analyzer::complete(sql, sql.len(), "postgres", Some(&catalog), 1);
    assert_eq!((found.candidates.len(), found.incomplete), (1, true));
    assert_eq!(found.replace, sql.len()..sql.len());
}

fn names(found: &[RelationRef<'_>]) -> Vec<String> {
    found
        .iter()
        .map(|r| match r.name.schema {
            Some(schema) => format!("{schema}.{}:{:?}", r.name.name, r.kind),
            None => format!("{}:{:?}", r.name.name, r.kind),
        })
        .collect()
}

#[test]
fn visible_relations_list_the_path_first() {
    let c = load(
        "CREATE SCHEMA app; SET search_path TO app, public;
        CREATE TABLE users (id int); CREATE TABLE public.users (id text);
        CREATE TABLE public.pg_users (id int); CREATE TABLE public.user_roles (id int);
        CREATE TABLE public.pg_class (id int); CREATE TABLE other.user_secrets (id int);",
        "postgres",
    );
    let found = c.visible_relations_with_prefix("", 4);
    assert_eq!(
        names(&found)[..3],
        [
            "app.users:Table",
            "public.pg_users:Table",
            "public.user_roles:Table"
        ]
    );
    assert_eq!(names(&found)[3], "pg_catalog.pg_attrdef:Table");
    let found = c.visible_relations_with_prefix("pg_cla", 10);
    assert_eq!(names(&found), ["pg_catalog.pg_class:Table"]);
    let found = c.visible_relations_with_prefix("USER", 10);
    assert_eq!(
        names(&found),
        ["app.users:Table", "public.user_roles:Table"]
    );
    let c = load(
        "CREATE SCHEMA app; SET search_path TO app, public;
        CREATE TABLE a1 (id int); CREATE TABLE a2 (id int);
        CREATE TABLE public.a1 (id int); CREATE TABLE public.a2 (id int);
        CREATE TABLE public.a3 (id int); CREATE TABLE public.a4 (id int);",
        "postgres",
    );
    let found = c.visible_relations_with_prefix("a", 3);
    assert_eq!(
        names(&found),
        ["app.a1:Table", "app.a2:Table", "public.a3:Table"]
    );
}

#[test]
fn schema_narrows_to_one_schema() {
    let c = load(
        "CREATE TABLE users (id int); CREATE TABLE other.users (id int);
        CREATE TABLE other.user_secrets (id int); CREATE TABLE \"Other\".users (id int);",
        "postgres",
    );
    let found = c.relations_with_prefix("us", Some("other"), 10);
    assert_eq!(
        names(&found),
        ["other.user_secrets:Table", "other.users:Table"]
    );
    let found = c.relations_with_prefix("", Some("OTHER"), 10);
    assert_eq!(found.len(), 2);
    let found = c.relations_with_prefix("", Some("\"Other\""), 10);
    assert_eq!(names(&found), ["Other.users:Table"]);
    let found = c.relations_with_prefix("col", Some("information_schema"), 10);
    assert_eq!(names(&found), ["information_schema.columns:Table"]);
    assert!(c.relations_with_prefix("col", None, 10).is_empty());
}

#[test]
fn views_and_unknown_shapes() {
    let c = load(
        "CREATE TABLE ta (id int, name text); CREATE VIEW tv AS SELECT id FROM ta;
        CREATE TABLE tu (LIKE missing);",
        "postgres",
    );
    let found = c.relations_with_prefix("t", None, 10);
    assert_eq!(
        names(&found),
        ["public.ta:Table", "public.tu:Unknown", "public.tv:View"]
    );
    assert!(
        matches!(c.columns_of(found[0].name.key), Some(Columns::Table(cols)) if cols.len() == 2)
    );
    assert!(matches!(c.columns_of("tv"), Some(Columns::View(cols)) if cols.len() == 1));
    assert!(c.columns_of(found[1].name.key).is_none());
    assert!(c.columns_of("missing").is_none());
}

#[test]
fn functions_and_types() {
    let c = load(
        "CREATE FUNCTION total() RETURNS int LANGUAGE sql AS 'select 1';
        CREATE FUNCTION tally() LANGUAGE sql AS 'select 1';
        CREATE TYPE tone AS ENUM ('a'); CREATE TYPE tpoint AS (x int);
        CREATE DOMAIN tpct AS int;",
        "postgres",
    );
    let functions: Vec<_> = c
        .functions_with_prefix("t", Some("public"), 10)
        .iter()
        .map(|f| f.name)
        .collect();
    assert_eq!(functions, ["tally", "total"]);
    assert_eq!(
        c.functions_with_prefix("tot", None, 10)[0].key,
        "public.total"
    );
}

#[test]
fn foreign_keys_reach_tables_defined_later() {
    let c = load(
        "SET search_path = app;
        CREATE TABLE a (b_id int REFERENCES b, c_id int REFERENCES c (code), gone int REFERENCES gone);
        CREATE TABLE app.b (id int PRIMARY KEY);
        CREATE TABLE app.c (code text UNIQUE);",
        "postgres",
    );
    let joins: Vec<_> = c
        .joins_with_prefix("app.a", "", 10)
        .into_iter()
        .map(|j| (j.table.key, j.pairs))
        .collect();
    assert_eq!(
        joins,
        [
            ("app.b", vec![("id", "b_id")]),
            ("app.c", vec![("code", "c_id")]),
        ]
    );
}

#[test]
fn joins_of_views_unknown_tables_and_dangling_keys() {
    let c = load(
        "CREATE TABLE p (id int PRIMARY KEY);
        CREATE TABLE c (pid int REFERENCES p (id), x int REFERENCES nope (id));
        CREATE VIEW v AS SELECT id FROM p;",
        "postgres",
    );
    assert!(c.joins_with_prefix("nope", "", 5).is_empty());
    assert!(c.joins_with_prefix("v", "", 5).is_empty());
    let tables: Vec<_> = c
        .joins_with_prefix("p", "", 5)
        .iter()
        .map(|j| j.table.name)
        .collect();
    assert_eq!(tables, ["c"]);
}
