//! What a loaded schema holds, read through `analyze_select`, `analyze_with_diagnostics` and
//! `load_schema_with_skipped`: the columns of tables and views after the statements that
//! change them, in any order, their keys and the entities they hold, and the system relations.

use std::collections::BTreeSet;

use sqlty_sql::analyzer::{
    analyze_select, analyze_with_diagnostics, infer_type, load_schema_with_skipped, Column,
    Nullability, Schema,
};
use sqlty_sql::diagnostics::Rule;

fn load(sql: &str, dialect: &str) -> Schema {
    load_schema_with_skipped(sql, dialect).0
}

fn pg(sql: &str) -> Schema {
    load(sql, "postgres")
}

fn columns(schema: &Schema, dialect: &str, name: &str) -> Option<Vec<Column>> {
    let found = analyze_select(&format!("SELECT * FROM {name}"), dialect, Some(schema))?;
    match found.as_slice() {
        [star] if star.name == "*" => None,
        _ => Some(found),
    }
}

fn table(schema: &Schema, name: &str) -> Option<Vec<Column>> {
    columns(schema, "postgres", name)
}

fn cols(schema: &Schema, name: &str) -> Vec<String> {
    spelled(&table(schema, name).unwrap_or_default())
}

fn spelled(columns: &[Column]) -> Vec<String> {
    columns
        .iter()
        .map(|c| format!("{}:{}", c.name, c.sql_type.as_deref().unwrap_or("?")))
        .collect()
}

fn not_null(columns: &[Column]) -> Vec<bool> {
    columns
        .iter()
        .map(|c| c.nullability == Nullability::NonNull)
        .collect()
}

fn defines(schema: &Schema, name: &str) -> bool {
    let (_, diagnostics) =
        analyze_with_diagnostics(&format!("SELECT * FROM {name}"), "postgres", Some(schema));
    diagnostics.iter().all(|d| d.rule != Rule::UnknownTable)
}

#[test]
fn module_example_alter_table_adds_a_column() {
    let c = pg("CREATE TABLE users (id int PRIMARY KEY, name text); \
         ALTER TABLE users ADD COLUMN age int NOT NULL;");
    let columns = table(&c, "users").unwrap();
    assert_eq!(columns.len(), 3);
    assert_eq!(not_null(&columns), [true, false, true]);
}

#[test]
fn a_column_is_found_by_name_in_a_wide_table() {
    let columns: Vec<String> = (0..300).rev().map(|i| format!("c{i} int")).collect();
    let c = pg(&format!(
        "CREATE TABLE t ({}); CREATE VIEW v AS SELECT 1 AS x;",
        columns.join(", ")
    ));
    for i in 0..300 {
        let found = analyze_select(&format!("SELECT c{i} FROM t"), "postgres", Some(&c)).unwrap();
        assert_eq!(found[0].name, format!("c{i}"));
        assert_eq!(found[0].sql_type.as_deref(), Some("INT"));
    }
    let unknown_column = |sql: &str| {
        let (_, diagnostics) = analyze_with_diagnostics(sql, "postgres", Some(&c));
        diagnostics.iter().any(|d| d.rule == Rule::UnknownColumn)
    };
    assert!(unknown_column("SELECT c300 FROM t"));
    assert!(unknown_column("SELECT \"\" FROM t"));
    assert_eq!(
        infer_type("SELECT x FROM v", "postgres", Some(&c)).as_deref(),
        Some("tuple[int]")
    );
    let (_, diagnostics) = analyze_with_diagnostics("SELECT c1 FROM nope", "postgres", Some(&c));
    assert!(diagnostics.iter().any(|d| d.rule == Rule::UnknownTable));
}

#[test]
fn alter_table_changes_columns() {
    let c = pg("CREATE TABLE t (a int, b text, c int);
        ALTER TABLE t ADD COLUMN d bool NOT NULL;
        ALTER TABLE t DROP COLUMN b;
        ALTER TABLE t RENAME COLUMN c TO cc;
        ALTER TABLE t ALTER COLUMN a TYPE bigint;
        ALTER TABLE t ALTER COLUMN a SET NOT NULL;");
    assert_eq!(cols(&c, "t"), ["a:BIGINT", "cc:INT", "d:BOOLEAN"]);
    assert_eq!(not_null(&table(&c, "t").unwrap()), [true, false, true]);
}

#[test]
fn statements_may_come_in_any_order() {
    let c = pg("ALTER TABLE t ADD COLUMN b text;
        CREATE VIEW v AS SELECT a, b FROM t;
        CREATE TABLE t (a int);");
    assert_eq!(cols(&c, "t"), ["a:INT", "b:TEXT"]);
    assert_eq!(table(&c, "v").unwrap().len(), 2);
}

#[test]
fn search_path_and_qualified_names() {
    let c = pg("CREATE SCHEMA app;
        SET search_path TO app, public;
        CREATE TABLE users (id int);
        CREATE TABLE public.users (id text);");
    assert_eq!(cols(&c, "users"), ["id:INT"]);
    assert_eq!(cols(&c, "public.users"), ["id:TEXT"]);
    assert_eq!(cols(&c, "app.users"), ["id:INT"]);
}

#[test]
fn a_name_is_folded_and_found_along_the_search_path_at_any_length() {
    let long = "x".repeat(200);
    let c = pg(&format!(
        "CREATE SCHEMA app; SET search_path TO app, public;
        CREATE TABLE Users (id int); CREATE TABLE \"Mixed\".\"AbΣ\" (id text);
        CREATE TABLE db.\"Public\".\"Σt\" (id int); CREATE TABLE {long} (id int);"
    ));
    assert_eq!(cols(&c, "USERS"), ["id:INT"]);
    assert_eq!(cols(&c, "app.users"), ["id:INT"]);
    assert_eq!(cols(&c, "\"Mixed\".\"AbΣ\""), ["id:TEXT"]);
    assert!(table(&c, "mixed.abσ").is_none());
    assert_eq!(cols(&c, "\"Public\".\"Σt\""), ["id:INT"]);
    assert_eq!(cols(&c, &long.to_uppercase()), ["id:INT"]);
    assert!(table(&c, "missing").is_none());
    let e = pg("CREATE TYPE État AS ENUM ('a'); CREATE TABLE t (e ÉTAT);");
    assert_eq!(
        table(&e, "t").unwrap()[0].python_type.as_deref(),
        Some("typing.Literal['a']")
    );
    let m = load("CREATE TABLE ΣT (id int)", "mysql");
    assert_eq!(
        spelled(&columns(&m, "mysql", "σt").unwrap_or_default()),
        ["id:INT"]
    );
}

#[test]
fn an_ambiguous_bare_name_is_unknown() {
    let c = pg("CREATE TABLE a.t (x int); CREATE TABLE b.t (x text);");
    assert!(table(&c, "t").is_none());
    assert_eq!(cols(&c, "a.t"), ["x:INT"]);
}

#[test]
fn inherits_partition_and_like_copy_columns() {
    let c = pg("CREATE TABLE child (extra int) INHERITS (base);
        CREATE TABLE base (id int NOT NULL);
        CREATE TABLE part PARTITION OF parent FOR VALUES FROM (1) TO (10);
        CREATE TABLE parent (k int) PARTITION BY RANGE (k);
        CREATE TABLE named PARTITION OF parent (k NOT NULL) FOR VALUES FROM (10) TO (20);
        CREATE TABLE copy (LIKE base INCLUDING ALL, more text);
        ALTER TABLE parent ADD COLUMN v text;");
    assert_eq!(cols(&c, "child"), ["id:INT", "extra:INT"]);
    assert_eq!(cols(&c, "part"), ["k:INT", "v:TEXT"]);
    assert_eq!(cols(&c, "named"), ["k:INT", "v:TEXT"]);
    assert_eq!(cols(&c, "copy"), ["id:INT", "more:TEXT"]);
    assert!(not_null(&table(&c, "copy").unwrap())[0]);
}

#[test]
fn a_renamed_parent_still_alters_its_children() {
    let c = pg("CREATE TABLE base (id int);
        CREATE TABLE child (extra int) INHERITS (base);
        ALTER TABLE base RENAME TO root;
        ALTER TABLE root ADD COLUMN v text;");
    assert_eq!(cols(&c, "child"), ["id:INT", "extra:INT", "v:TEXT"]);
}

#[test]
fn a_table_renamed_over_another_replaces_it() {
    let c = pg("CREATE TABLE a (x int); CREATE TABLE b (y int); ALTER TABLE a RENAME TO b;");
    assert_eq!(cols(&c, "b"), ["x:INT"]);
    assert!(!defines(&c, "a"));
}

#[test]
fn an_unknown_like_source_leaves_an_unknown_shape() {
    let c = pg("CREATE TABLE copy (LIKE missing);");
    assert!(table(&c, "copy").is_none());
    assert!(defines(&c, "copy"));
}

#[test]
fn an_unparsable_alter_leaves_an_unknown_shape() {
    let c = pg("CREATE TABLE t (a int);
        ALTER TABLE t SET SCHEMA other;
        CREATE TABLE u (a int);
        ALTER TABLE u OWNER TO me;");
    assert!(table(&c, "t").is_none());
    assert_eq!(cols(&c, "u"), ["a:INT"]);
}

#[test]
fn an_enum_altered_before_it_is_created_keeps_its_values() {
    let c = pg("CREATE TABLE t (m mood);
        ALTER TYPE mood ADD VALUE 'meh' BEFORE 'sad';
        CREATE TYPE mood AS ENUM ('happy', 'sad');");
    let column = &table(&c, "t").unwrap()[0];
    assert_eq!(
        column.python_type.as_deref(),
        Some("typing.Literal['happy', 'meh', 'sad']")
    );
}

#[test]
fn drop_removes_tables_views_and_types() {
    let c = pg(
        "CREATE TABLE a (x int); CREATE TABLE b (x int); CREATE VIEW v AS SELECT x FROM b;
        DROP TABLE a; DROP VIEW v; DROP TABLE IF EXISTS missing;
        CREATE TYPE e AS ENUM ('x'); DROP TYPE e;
        CREATE TABLE t (m e);",
    );
    assert!(!defines(&c, "a") && !defines(&c, "v"));
    assert!(table(&c, "b").is_some());
    assert_eq!(table(&c, "t").unwrap()[0].python_type, None);
}

#[test]
fn a_table_created_after_its_drop_is_kept() {
    let c = pg("DROP TABLE t; CREATE TABLE t (a int);");
    assert_eq!(cols(&c, "t"), ["a:INT"]);
}

#[test]
fn functions_return_scalars_sets_and_rows() {
    let c = pg("CREATE FUNCTION one() RETURNS int LANGUAGE sql AS 'select 1';
        CREATE FUNCTION many(a int, b text DEFAULT 'x') RETURNS SETOF text LANGUAGE sql AS 'select 1';
        CREATE FUNCTION rows(a int) RETURNS TABLE(id int, name text) LANGUAGE sql AS 'select 1, 2';
        CREATE TABLE t (id int);
        CREATE FUNCTION of_t() RETURNS SETOF t LANGUAGE sql AS 'select 1';
        CREATE FUNCTION f(x int) RETURNS int LANGUAGE sql AS 'select 1';
        CREATE FUNCTION f(x text) RETURNS SETOF int LANGUAGE sql AS 'select 1';
        CREATE VIEW v AS SELECT id FROM t;");
    let select = |sql: &str| analyze_select(sql, "postgres", Some(&c)).unwrap();
    assert_eq!(
        select("SELECT one()")[0].python_type.as_deref(),
        Some("int")
    );
    assert_eq!(select("SELECT one(1)")[0].python_type, None);
    assert_eq!(
        select("SELECT * FROM many(1)")[0].python_type.as_deref(),
        Some("str")
    );
    assert_eq!(select("SELECT * FROM rows(1)").len(), 2);
    assert_eq!(select("SELECT * FROM of_t()").len(), 1);
    assert_eq!(select("SELECT f(NULL)")[0].python_type, None);
    assert_eq!(not_null(&select("SELECT COALESCE(id, id) FROM v")), [false]);
}

#[test]
fn a_redefined_function_with_an_unreadable_body_is_unknown() {
    let c = pg("CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'select 1';
        CREATE OR REPLACE FUNCTION f() RETURNS int LANGUAGE sql AS $$ select 1 $$ SECURITY NONSENSE;");
    assert_eq!(
        analyze_select("SELECT f()", "postgres", Some(&c)).unwrap()[0].python_type,
        None
    );
}

#[test]
fn builtin_relations_are_always_there() {
    let c = pg("");
    assert!(table(&c, "pg_class").is_some());
    assert!(table(&c, "pg_catalog.pg_namespace").is_some());
    assert!(table(&c, "information_schema.columns").is_some());
    assert!(table(&c, "columns").is_none());
    assert!(c.is_empty());
}

#[test]
fn primary_keys_and_serials_are_not_null() {
    let c = pg("CREATE TABLE t (a int PRIMARY KEY, b serial, c int, d int, PRIMARY KEY (a, d));");
    assert_eq!(
        not_null(&table(&c, "t").unwrap()),
        [true, true, false, true]
    );
}

#[test]
fn other_dialects_ignore_postgres_statements() {
    let c = load(
        "CREATE TABLE db.t (a INT); ALTER TABLE t ADD COLUMN b INT; DROP TABLE t;",
        "duckdb",
    );
    assert_eq!(columns(&c, "duckdb", "t").map(|c| c.len()), Some(1));
    assert!(columns(&c, "duckdb", "pg_class").is_none());
}

#[test]
fn mysql_and_sqlite_follow_alter_and_drop() {
    for dialect in ["mysql", "sqlite"] {
        let c = load(
            "CREATE TABLE t (a INT); ALTER TABLE t ADD COLUMN b INT; \
             CREATE TABLE u (a INT); DROP TABLE u;",
            dialect,
        );
        assert_eq!(
            columns(&c, dialect, "t").map(|c| c.len()),
            Some(2),
            "{dialect}"
        );
        assert!(columns(&c, dialect, "u").is_none(), "{dialect}");
    }
}

fn assert_fast(sql: &str) -> Schema {
    let start = std::time::Instant::now();
    let catalog = pg(sql);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(5),
        "load took {:?}",
        start.elapsed()
    );
    catalog
}

#[test]
fn statements_that_never_resolve_load_fast() {
    let mut sql = String::new();
    for i in 0..2000 {
        sql += &format!("CREATE TABLE t{i} (id int);\n");
        sql += &format!("ALTER TABLE ext{i} ADD COLUMN x int;\n");
    }
    let catalog = assert_fast(&sql);
    assert_eq!(cols(&catalog, "t1999"), ["id:INT"]);
}

#[test]
fn many_views_over_altered_tables_load_fast() {
    let mut sql = String::new();
    for i in 0..2000 {
        sql += &format!("CREATE TABLE t{i} (id int);\n");
        sql += &format!("ALTER TABLE t{i} ADD COLUMN c int;\n");
        sql += &format!("CREATE VIEW v{i} AS SELECT * FROM t{i};\n");
    }
    let catalog = assert_fast(&sql);
    assert_eq!(table(&catalog, "v1999").unwrap().len(), 2);
}

#[test]
fn a_view_chain_loads_fast() {
    let mut sql = String::from("CREATE TABLE v0 (id int);\n");
    for i in 1..1500 {
        sql += &format!("CREATE VIEW v{i} AS SELECT id FROM v{};\n", i - 1);
    }
    let catalog = assert_fast(&sql);
    assert_eq!(table(&catalog, "v1499").unwrap().len(), 1);
}

#[test]
fn degraded_objects_are_reported() {
    let (c, skipped) = load_schema_with_skipped(
        "CREATE TABLE a (x int); ALTER TABLE a SET SCHEMA other;
         CREATE TABLE b (x int); ALTER TABLE b SET (fillfactor = 70);
         CREATE TABLE c (LIKE nothing);
         CREATE TYPE e AS ENUM ('x'); ALTER TYPE e SET SCHEMA other;",
        "postgres",
    );
    assert!(table(&c, "a").is_none() && table(&c, "b").is_some());
    let names: Vec<_> = skipped
        .iter()
        .map(|(kind, name)| format!("{kind} {name}"))
        .collect();
    assert_eq!(names, ["table a", "type e", "table c"]);
}

#[test]
fn if_not_exists_keeps_the_existing_relation() {
    let c = pg("CREATE TABLE t (a int);
        CREATE TABLE IF NOT EXISTS t (a text, b text);
        CREATE VIEW v AS SELECT a FROM t;
        CREATE VIEW IF NOT EXISTS v AS SELECT a, a AS b FROM t;
        CREATE TABLE IF NOT EXISTS fresh (c int);");
    assert_eq!(cols(&c, "t"), ["a:INT"]);
    assert_eq!(table(&c, "v").unwrap().len(), 1);
    assert_eq!(cols(&c, "fresh"), ["c:INT"]);
}

#[test]
fn a_renamed_enum_keeps_its_columns_literal() {
    let c = pg("CREATE TYPE mood AS ENUM ('a', 'b');
        CREATE TABLE t (m mood);
        ALTER TYPE mood RENAME TO feel;
        ALTER TYPE feel ADD VALUE 'c';
        CREATE TABLE u (f feel, m2 mood);");
    let t = table(&c, "t").unwrap();
    assert_eq!(t[0].sql_type.as_deref(), Some("FEEL"));
    assert_eq!(
        t[0].python_type.as_deref(),
        Some("typing.Literal['a', 'b', 'c']")
    );
    assert_eq!(table(&c, "u").unwrap()[0].sql_type.as_deref(), Some("FEEL"));
}

#[test]
#[ignore = "timing, run by hand in release mode"]
fn perf_view_then_many_functions() {
    for n in [500, 1000, 2000, 4000] {
        let mut sql =
            String::from("CREATE TABLE t (id integer);\nCREATE VIEW v AS SELECT id FROM t;\n");
        for i in 0..n {
            sql.push_str(&format!(
                "CREATE FUNCTION f{i}(a integer) RETURNS integer LANGUAGE sql AS 'SELECT 1';\n"
            ));
        }
        let start = std::time::Instant::now();
        let catalog = pg(&sql);
        let elapsed = start.elapsed();
        assert!(table(&catalog, "t").is_some());
        println!("perf view + {n:5} functions: {elapsed:>10.2?}");
    }
}

#[test]
fn views_see_functions_changed_after_the_cache_was_built() {
    let c = pg("CREATE TABLE t (id int);
        CREATE VIEW v1 AS SELECT id FROM t;
        CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'select 1';
        CREATE VIEW v2 AS SELECT f() AS x;
        CREATE OR REPLACE FUNCTION f() RETURNS text LANGUAGE sql AS 'select 1';
        CREATE VIEW v3 AS SELECT f() AS x;
        DROP FUNCTION f();
        CREATE VIEW v4 AS SELECT f() AS x;");
    assert_eq!(spelled(&table(&c, "v2").unwrap()), ["x:INT"]);
    assert_eq!(spelled(&table(&c, "v3").unwrap()), ["x:TEXT"]);
    assert_eq!(spelled(&table(&c, "v4").unwrap()), ["x:?"]);
}

#[test]
fn a_setof_table_function_follows_alter_after_the_cache_was_built() {
    let c = pg("CREATE TABLE t (id int);
        CREATE FUNCTION rows() RETURNS SETOF t LANGUAGE sql AS 'select 1';
        CREATE VIEW v1 AS SELECT * FROM rows();
        ALTER TABLE t ADD COLUMN name text;
        CREATE VIEW v2 AS SELECT * FROM rows();
        ALTER TABLE t OWNER TO app;
        CREATE VIEW v3 AS SELECT * FROM rows();");
    assert_eq!(cols(&c, "v1"), ["id:INT"]);
    assert_eq!(cols(&c, "v2"), ["id:INT", "name:TEXT"]);
    assert_eq!(cols(&c, "v3"), ["id:INT", "name:TEXT"]);
}

#[test]
fn a_function_returning_a_row_follows_its_table() {
    let c = pg("CREATE TABLE t (id int);
        CREATE VIEW v1 AS SELECT id FROM t;
        CREATE FUNCTION f() RETURNS t LANGUAGE sql AS 'select 1';
        ALTER TABLE t ADD COLUMN name text;
        CREATE VIEW v2 AS SELECT * FROM f();");
    assert_eq!(cols(&c, "v2"), ["id:INT", "name:TEXT"]);
}

#[test]
fn a_function_changed_before_a_rebuild_resolves_with_it() {
    let c = pg("CREATE TABLE t (id int);
        CREATE VIEW v1 AS SELECT id FROM t;
        CREATE FUNCTION f() RETURNS SETOF u LANGUAGE sql AS 'select 1';
        CREATE TABLE u (name text);
        CREATE VIEW v2 AS SELECT * FROM f();");
    assert_eq!(cols(&c, "v2"), ["name:TEXT"]);
}

#[test]
fn a_function_changed_before_a_type_is_resolved_in_the_rebuild() {
    let c = pg("CREATE TABLE t (id int);
        CREATE VIEW v1 AS SELECT id FROM t;
        CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'select 1';
        CREATE TYPE e AS ENUM ('a');
        CREATE VIEW v2 AS SELECT f() AS n;");
    assert_eq!(cols(&c, "v2"), ["n:INT"]);
}

#[test]
fn a_view_waiting_with_a_table_is_read_after_it() {
    let c = pg("CREATE TABLE a (LIKE nope); CREATE VIEW v AS SELECT 1 AS x FROM nope2;");
    assert_eq!(cols(&c, "v"), ["x:INT"]);
}

fn entities(schema: &Schema, dialect: &str, sql: &str) -> Vec<String> {
    analyze_with_diagnostics(sql, dialect, Some(schema))
        .1
        .into_iter()
        .filter(|d| d.rule == Rule::EntityMismatch)
        .map(|d| d.message)
        .collect()
}

fn keyed(schema: &Schema, dialect: &str, columns: &[&str]) -> Vec<String> {
    columns
        .iter()
        .filter(|c| {
            !entities(
                schema,
                dialect,
                &format!("SELECT 1 FROM t, o WHERE t.{c} = o.id"),
            )
            .is_empty()
        })
        .map(|c| (*c).to_string())
        .collect()
}

#[test]
fn unique_keys_follow_constraints_indexes_and_drops() {
    let c = pg("CREATE TABLE o (id int PRIMARY KEY);
        CREATE TABLE t (a int PRIMARY KEY, b int UNIQUE, c int, d int, e int,
            CONSTRAINT t_cd UNIQUE (c, d));
        CREATE UNIQUE INDEX t_e ON t (e); CREATE UNIQUE INDEX t_lower ON t (lower(e::text));
        CREATE UNIQUE INDEX t_partial ON t (c) WHERE d > 0;
        ALTER TABLE t DROP CONSTRAINT t_cd; ALTER TABLE t ADD UNIQUE (d);
        ALTER TABLE t RENAME COLUMN e TO f;");
    assert_eq!(
        keyed(&c, "postgres", &["a", "b", "c", "d", "f"]),
        ["a", "b", "d", "f"]
    );
    let c = pg("CREATE TABLE o (id int PRIMARY KEY);
        CREATE TABLE t (a int); CREATE UNIQUE INDEX t_a ON t (a); DROP INDEX t_a;");
    assert!(keyed(&c, "postgres", &["a"]).is_empty());
    let c = pg("CREATE TABLE o (id int PRIMARY KEY);
        CREATE TABLE t (a int UNIQUE, b int, c int, UNIQUE (b, c));
        ALTER TABLE t DROP COLUMN a; ALTER TABLE t ADD COLUMN a int;
        ALTER TABLE t DROP COLUMN c; ALTER TABLE t ADD COLUMN c int;");
    assert!(keyed(&c, "postgres", &["a", "b", "c"]).is_empty());
    let c = load(
        "CREATE TABLE o (id INTEGER PRIMARY KEY); CREATE TABLE u (x TEXT, y TEXT, n INT);
        CREATE TABLE t (a TEXT, b TEXT, c TEXT, PRIMARY KEY (a, b));",
        "sqlite",
    );
    assert_eq!(keyed(&c, "sqlite", &["a", "b", "c"]), ["a", "b"]);
    let unproven = |sql: &str| {
        analyze_with_diagnostics(sql, "sqlite", Some(&c))
            .1
            .iter()
            .any(|d| d.rule == Rule::UnprovenJoin)
    };
    assert!(unproven("SELECT SUM(u.n) FROM t JOIN u ON t.a = u.x"));
    assert!(!unproven(
        "SELECT SUM(u.n) FROM t JOIN u ON t.a = u.x AND t.b = u.y"
    ));
    let c = load(
        "CREATE TABLE o (id INT PRIMARY KEY); CREATE TABLE t (a INT, b INT, UNIQUE KEY t_a (a));",
        "mysql",
    );
    assert_eq!(keyed(&c, "mysql", &["a", "b"]), ["a"]);
}

#[test]
fn entities_follow_foreign_keys_to_a_key() {
    let c = pg("CREATE TABLE a (id int PRIMARY KEY, note int);
        CREATE TABLE b (id int PRIMARY KEY REFERENCES a, a_id int REFERENCES a (id));
        CREATE TABLE c (b_id int REFERENCES b);
        CREATE TABLE x (id int PRIMARY KEY, y_id int UNIQUE);
        CREATE TABLE y (id int PRIMARY KEY, x_id int UNIQUE REFERENCES x (y_id));
        ALTER TABLE x ADD FOREIGN KEY (y_id) REFERENCES y (x_id);");
    let found = |sql: &str| entities(&c, "postgres", sql);
    assert_eq!(
        found("SELECT 1 FROM c, x WHERE c.b_id = x.id"),
        ["c.b_id holds a keys, x.id holds x keys"]
    );
    assert!(found("SELECT 1 FROM b, a WHERE b.a_id = a.id").is_empty());
    assert!(found("SELECT 1 FROM c, b WHERE c.b_id = b.a_id").is_empty());
    assert!(
        found("SELECT 1 FROM a, x WHERE a.note = x.id").is_empty(),
        "a column outside a key holds no entity"
    );
    assert!(found("SELECT 1 FROM x, y WHERE x.y_id = y.x_id").is_empty());
    assert_eq!(
        found("SELECT 1 FROM y, a WHERE y.x_id = a.id"),
        ["y.x_id holds x keys, a.id holds a keys"]
    );
}

#[test]
fn a_chain_of_foreign_keys_too_long_to_follow_is_not_judged() {
    let found = |length: usize| {
        let links: String = (1..length)
            .map(|i| {
                format!(
                    "CREATE TABLE t{i} (id int PRIMARY KEY REFERENCES t{});",
                    i - 1
                )
            })
            .collect();
        let c = pg(&format!(
            "CREATE TABLE o (id int PRIMARY KEY); CREATE TABLE t0 (id int PRIMARY KEY); {links}"
        ));
        let sql = format!("SELECT 1 FROM t{} t, o WHERE t.id = o.id", length - 1);
        analyze_with_diagnostics(&sql, "postgres", Some(&c)).1.len()
    };
    assert_eq!([found(20), found(50), found(80)], [2, 0, 0]);
}

#[test]
fn a_dropped_named_key_leaves_the_others() {
    let c = pg("CREATE TABLE p (id int PRIMARY KEY);
        CREATE TABLE q (id int PRIMARY KEY);
        CREATE TABLE c (pid int,
            CONSTRAINT k FOREIGN KEY (pid) REFERENCES p (id),
            CONSTRAINT k2 FOREIGN KEY (pid) REFERENCES p (id));
        ALTER TABLE c DROP CONSTRAINT k;
        CREATE VIEW v AS SELECT id FROM p;
        CREATE TABLE r (vid int REFERENCES v (id));");
    let found = |sql: &str| entities(&c, "postgres", sql);
    assert_eq!(
        found("SELECT 1 FROM c, q WHERE c.pid = q.id"),
        ["c.pid holds p keys, q.id holds q keys"]
    );
    assert!(found("SELECT 1 FROM v, q WHERE v.id = q.id").is_empty());
    assert!(found("SELECT 1 FROM r, q WHERE r.vid = q.id").is_empty());
}

#[test]
fn unmodelled_system_relations_are_read_as_unknown_columns() {
    let c = pg("CREATE TABLE pg_orders (id int);");
    let read = |name: &str| {
        let sql = format!("SELECT * FROM {name}");
        let (_, found) = analyze_with_diagnostics(&sql, "postgres", Some(&c));
        found.first().map(|d| d.rule)
    };
    assert_eq!(read("pg_orders"), None);
    assert_eq!(read("pg_class"), None);
    assert_eq!(read("pg_trigger"), Some(Rule::UnsupportedSyntax));
    assert_eq!(
        read("information_schema.sequences"),
        Some(Rule::UnsupportedSyntax)
    );
    assert_eq!(read("users"), Some(Rule::UnknownTable));
}

#[test]
fn common_types_have_the_same_sql_type_in_every_dialect() {
    let cases = [
        ("INTEGER", "INT"),
        ("INT", "INT"),
        ("INT4", "INT"),
        ("BIGINT", "BIGINT"),
        ("SMALLINT", "SMALLINT"),
        ("TEXT", "TEXT"),
        ("BOOLEAN", "BOOLEAN"),
        ("BOOL", "BOOLEAN"),
        ("UUID", "UUID"),
        ("DATE", "DATE"),
        ("BYTEA", "VARBINARY"),
        ("JSON", "JSON"),
        ("JSONB", "JSONB"),
        ("REAL", "FLOAT"),
        ("DOUBLE PRECISION", "DOUBLE"),
        ("VARCHAR", "VARCHAR"),
        ("CHAR", "CHAR"),
        ("VARCHAR(20)", "VARCHAR(20)"),
        ("TIMESTAMP", "TIMESTAMP"),
    ];
    for dialect in [
        "postgres",
        "mysql",
        "sqlite",
        "duckdb",
        "clickhouse",
        "bigquery",
    ] {
        for (sql, expected) in cases {
            let schema = load(&format!("CREATE TABLE t (a {sql})"), dialect);
            let typed = columns(&schema, dialect, "t").and_then(|c| c[0].sql_type.clone());
            let want = match (dialect, sql) {
                ("mysql", "TIMESTAMP") => Some("TIMESTAMPTZ"),
                ("mysql", "REAL") => Some("DOUBLE"),
                _ => Some(expected),
            };
            assert_eq!(typed.as_deref(), want, "{sql} in {dialect}");
        }
    }
    for (dialect, array) in [
        ("postgres", "TEXT[]"),
        ("sqlite", "TEXT[]"),
        ("duckdb", "TEXT[]"),
        ("clickhouse", "Array(String)"),
        ("bigquery", "ARRAY<STRING>"),
    ] {
        let schema = load(&format!("CREATE TABLE t (a {array})"), dialect);
        let typed = columns(&schema, dialect, "t").and_then(|c| c[0].sql_type.clone());
        assert_eq!(
            typed.as_deref(),
            Some("ARRAY<TEXT>"),
            "{array} in {dialect}"
        );
    }
}

#[test]
fn statements_on_one_table_change_it_as_before() {
    let c = pg("CREATE TABLE t (id int PRIMARY KEY, a int, b int);
        CREATE TABLE p (id int); CREATE TABLE ch () INHERITS (p);
        CREATE VIEW v0 AS SELECT * FROM t;
        CREATE VIEW w AS SELECT id FROM t;
        CREATE UNIQUE INDEX on_view ON w (id);
        CREATE TRIGGER on_view BEFORE INSERT ON w FOR EACH ROW EXECUTE FUNCTION f();
        ALTER TABLE t ADD COLUMN c int;
        ALTER TABLE t ADD COLUMN c text;
        ALTER TABLE t ADD COLUMN r int REFERENCES t;
        ALTER TABLE t ADD CONSTRAINT u UNIQUE (a, b);
        ALTER TABLE t ADD CONSTRAINT x UNIQUE (lower(b::text));
        ALTER TABLE t ADD CONSTRAINT f FOREIGN KEY (a) REFERENCES t (id);
        ALTER TABLE t ADD CONSTRAINT g FOREIGN KEY (b) REFERENCES missing (id);
        ALTER TABLE t ADD COLUMN m int, ADD CONSTRAINT h FOREIGN KEY (m) REFERENCES t (id);
        ALTER TABLE t ADD COLUMN n int, ADD CONSTRAINT i FOREIGN KEY (n) REFERENCES missing (id);
        ALTER TABLE t ADD CONSTRAINT k1 CHECK (b IS NOT NULL);
        ALTER TABLE t ADD CONSTRAINT k2 CHECK (a > 0);
        ALTER TABLE t ADD CONSTRAINT k3 CHECK (a IS NOT NULL OR c IS NOT NULL);
        CREATE TRIGGER g1 BEFORE INSERT ON t FOR EACH ROW EXECUTE FUNCTION f();
        DROP TRIGGER g1 ON t;
        DROP TRIGGER g1 ON t;
        ALTER TABLE p ADD COLUMN b int;
        ALTER TABLE ONLY p ADD COLUMN only_p int;
        ALTER TABLE w ADD COLUMN z int;
        DROP TABLE ch;
        CREATE VIEW v1 AS SELECT * FROM t;
        CREATE VIEW v2 AS SELECT * FROM p;");
    assert_eq!(
        cols(&c, "t"),
        ["id:INT", "a:INT", "b:INT", "c:INT", "r:INT", "m:INT", "n:INT"]
    );
    assert_eq!(table(&c, "v0").unwrap().len(), 3);
    assert_eq!(table(&c, "v1").unwrap().len(), 7);
    let joins: Vec<_> = c
        .joins_with_prefix("t", "", 10)
        .into_iter()
        .map(|join| (join.table.name, join.pairs))
        .collect();
    assert_eq!(
        joins,
        [
            ("t", vec![("id", "r")]),
            ("t", vec![("id", "a")]),
            ("t", vec![("id", "m")]),
            ("t", vec![("r", "id")]),
            ("t", vec![("a", "id")]),
            ("t", vec![("m", "id")])
        ]
    );
    let (_, written) =
        analyze_with_diagnostics("INSERT INTO t (id) VALUES (NULL)", "postgres", Some(&c));
    assert!(written.iter().any(|d| d.rule == Rule::NullWrite));
    assert_eq!(
        not_null(&table(&c, "t").unwrap()),
        [true, false, false, false, false, false, false]
    );
    let coalesced = analyze_select(
        "SELECT b, COALESCE(a, c), COALESCE(a, n) FROM t",
        "postgres",
        Some(&c),
    )
    .unwrap();
    assert_eq!(not_null(&coalesced), [true, true, false]);
    let unproven = |on: &str| {
        let sql = format!("SELECT SUM(p.id) FROM p JOIN t ON {on}");
        let (_, found) = analyze_with_diagnostics(&sql, "postgres", Some(&c));
        found.iter().any(|d| d.rule == Rule::UnprovenJoin)
    };
    assert!(unproven("t.a = p.id"));
    assert!(!unproven("t.a = p.id AND t.b = p.b"));
    assert_eq!(cols(&c, "p"), ["id:INT", "b:INT", "only_p:INT"]);
    assert_eq!(table(&c, "v2").unwrap().len(), 3);
    assert!(table(&c, "w").is_none() && defines(&c, "w") && !defines(&c, "ch"));

    let c = load(
        "CREATE TABLE t (id INT, a INT);
        CREATE TRIGGER g1 BEFORE INSERT ON t FOR EACH ROW SET NEW.a = 1;
        CREATE TRIGGER g2 BEFORE UPDATE ON t FOR EACH ROW SET NEW.a = 1;
        ALTER TABLE t ADD COLUMN b INT AFTER id;
        ALTER TABLE t ADD COLUMN c INT AFTER missing;
        ALTER TABLE t ADD COLUMN d INT FIRST;
        DROP TRIGGER g1;",
        "mysql",
    );
    let columns = columns(&c, "mysql", "t").unwrap();
    assert_eq!(spelled(&columns), ["d:INT", "id:INT", "b:INT", "a:INT"]);
    let returned = |sql: &str| not_null(&analyze_select(sql, "mysql", Some(&c)).unwrap());
    assert_eq!(returned("INSERT INTO t (a) VALUES (1) RETURNING a"), [true]);
    assert_eq!(
        returned("UPDATE t SET a = 1 WHERE id = 1 RETURNING a"),
        [false]
    );
}

const MAX_COLUMNS: usize = 4096;
const MAX_SCHEMA_COLUMNS: usize = 1 << 21;
const MAX_RETRIED: usize = 1 << 24;
const MAX_WRITTEN: usize = 1 << 22;

fn wide(name: &str, width: usize) -> String {
    let columns: Vec<String> = (0..width).map(|i| format!("c{i} int")).collect();
    format!("CREATE TABLE {name} ({});\n", columns.join(", "))
}

fn unknown_shape(schema: &Schema, name: &str) -> bool {
    table(schema, name).is_none() && defines(schema, name)
}

#[test]
fn a_table_wider_than_max_columns_is_unknown() {
    let sql = wide("ok", MAX_COLUMNS) + &wide("wide", MAX_COLUMNS + 1);
    let (c, skipped) = load_schema_with_skipped(&sql, "postgres");
    assert_eq!(table(&c, "ok").map(|t| t.len()), Some(MAX_COLUMNS));
    assert!(unknown_shape(&c, "wide"));
    assert_eq!(skipped, [("limit", "public.wide".to_string())]);
}

#[test]
fn relations_past_the_schema_columns_are_unknown() {
    let copies = MAX_SCHEMA_COLUMNS / MAX_COLUMNS + 16;
    let mut sql = wide("big", MAX_COLUMNS) + "CREATE SCHEMA s;\n";
    for i in 0..copies {
        sql += &format!("CREATE TABLE s.t{i} (LIKE big);\n");
    }
    sql += "CREATE TABLE copy (LIKE big);\nCREATE TABLE child () INHERITS (big);\n";
    sql += &wide("one", MAX_COLUMNS);
    sql += "CREATE VIEW v AS SELECT * FROM big;
        DROP SCHEMA s CASCADE;
        CREATE TABLE two (a int);
        CREATE TABLE copy2 (LIKE big);";
    let (c, skipped) = load_schema_with_skipped(&sql, "postgres");
    for name in ["copy", "child", "one", "v"] {
        assert!(unknown_shape(&c, name), "{name}");
    }
    assert_eq!(cols(&c, "two"), ["a:INT"]);
    assert_eq!(table(&c, "copy2").map(|t| t.len()), Some(MAX_COLUMNS));
    let (copied, rest) = skipped.split_at(skipped.len() - 4);
    assert!(copied.iter().all(|(_, name)| name.starts_with("s.t")));
    assert_eq!(
        rest,
        [
            ("limit", "copy".to_string()),
            ("limit", "child".to_string()),
            ("limit", "public.one".to_string()),
            ("limit", "public.v".to_string()),
        ]
    );
}

#[test]
fn a_long_schema_may_hold_as_many_columns_as_it_spells_out() {
    let copies = MAX_SCHEMA_COLUMNS / MAX_COLUMNS + 16;
    let last = format!("t{}", copies - 1);
    let mut sql = wide("big", MAX_COLUMNS);
    for i in 0..copies {
        sql += &format!("CREATE TABLE t{i} (LIKE big);\n");
    }
    sql += &" ".repeat(2 * MAX_SCHEMA_COLUMNS);
    let (c, skipped) = load_schema_with_skipped(&sql, "postgres");
    assert!(table(&c, &last).is_some() && skipped.is_empty());
}

#[test]
fn a_view_past_the_limits_counts_as_it_is_held() {
    let copies = MAX_SCHEMA_COLUMNS / MAX_COLUMNS + 32;
    let mut sql = wide("big", MAX_COLUMNS);
    for i in 0..copies {
        sql += &format!("CREATE VIEW f{i} AS SELECT * FROM big;\n");
    }
    sql += "CREATE VIEW limited AS SELECT * FROM big;\n";
    for i in 0..copies {
        sql += &format!("DROP VIEW f{i};\n");
    }
    sql += "DROP TABLE big;\n";
    sql += &wide("e", MAX_COLUMNS + 1);
    sql += "ALTER TABLE e RENAME TO limited;";
    let (c, skipped) = load_schema_with_skipped(&sql, "sqlite");
    assert!(skipped.contains(&("limit", "public.limited".to_string())));
    assert!(unknown_shape(&c, "limited"));
}

#[test]
fn a_chain_written_backwards_stops_after_max_retried() {
    let n = 2 * (MAX_RETRIED as f64 / 16.0).sqrt() as usize;
    let mut sql: String = (0..n)
        .map(|i| format!("CREATE TABLE t{i} (LIKE t{});\n", i + 1))
        .collect();
    sql += &format!("CREATE TABLE t{n} (a int);");
    let (c, skipped) = load_schema_with_skipped(&sql, "postgres");
    assert_eq!(cols(&c, &format!("t{}", n - 1)), ["a:INT"]);
    assert!(unknown_shape(&c, "t0"));
    assert!(skipped.contains(&("table", "t0".to_string())));
}

fn indexes(n: usize) -> String {
    (0..n)
        .map(|i| format!("CREATE UNIQUE INDEX i{i} ON big (c{});\n", i % MAX_COLUMNS))
        .collect()
}

fn writes_past_the_limit(sql: impl Fn(usize) -> String) -> String {
    let mut n = MAX_WRITTEN / MAX_COLUMNS;
    while n * MAX_COLUMNS <= MAX_WRITTEN + sql(n).len() / 2 {
        n += 1;
    }
    sql(n)
}

#[test]
fn loading_stops_after_max_written_columns() {
    let sql = writes_past_the_limit(|n| {
        "CREATE TABLE waits (LIKE later);\n".to_string()
            + &wide("big", MAX_COLUMNS)
            + &indexes(n - 1)
            + "CREATE TABLE later (a int);\nCREATE TABLE ignored (a int);"
    });
    let (c, skipped) = load_schema_with_skipped(&sql, "postgres");
    assert!(!defines(&c, "later") && !defines(&c, "waits"));
    assert_eq!(
        skipped,
        [
            ("limit", "CREATE TABLE later (a int) and later".to_string()),
            ("limit", "1 statements waiting on others".to_string()),
        ]
    );
    let sql = sql.replacen("CREATE TABLE waits (LIKE later);\n", "", 1);
    assert_eq!(
        load_schema_with_skipped(&sql, "postgres").1,
        [("limit", "CREATE TABLE later (a int) and later".to_string())]
    );
}

#[test]
fn statements_waiting_on_others_stop_after_max_written_columns() {
    let sql = writes_past_the_limit(|n| indexes(n) + &wide("big", MAX_COLUMNS));
    let (c, skipped) = load_schema_with_skipped(&sql, "postgres");
    assert_eq!(table(&c, "big").map(|t| t.len()), Some(MAX_COLUMNS));
    assert_eq!(
        skipped,
        [("limit", "1 statements waiting on others".to_string())]
    );
    let sql = writes_past_the_limit(|n| {
        wide("big", MAX_COLUMNS)
            + &indexes(n - 2)
            + "CREATE VIEW v1 AS SELECT big.* FROM big, missing;
               CREATE VIEW v2 AS SELECT big.* FROM big, missing;"
    });
    let (c, skipped) = load_schema_with_skipped(&sql, "postgres");
    assert!(defines(&c, "v1") && !defines(&c, "v2"));
    assert_eq!(
        skipped,
        [("limit", "1 statements waiting on others".to_string())]
    );
}

fn large_enum(statements: &str) -> Option<Vec<String>> {
    let labels: Vec<String> = (0..=64).map(|i| format!("'l{i}'")).collect();
    let labels = labels.join(", ");
    let create = format!("CREATE TYPE f AS ENUM ({labels}); ALTER TYPE f RENAME TO e;");
    let statements = statements.replace("{create}", &create);
    let c = pg(&format!("{create} {statements} CREATE TABLE t (m e);"));
    let literal = table(&c, "t")?.first()?.python_type.clone()?;
    let inner = literal.strip_prefix("typing.Literal[")?.strip_suffix(']')?;
    Some(
        inner
            .split(", ")
            .map(|label| label.trim_matches('\'').to_string())
            .collect(),
    )
}

#[test]
fn a_view_reads_the_values_added_before_it() {
    let c = pg("CREATE TYPE mood AS ENUM ('a');
        CREATE TABLE t (id INT, k mood);
        CREATE TABLE u (id INT);
        CREATE FUNCTION f(INT) RETURNS mood LANGUAGE sql AS 'SELECT NULL';
        CREATE VIEW lists AS SELECT array_agg(k) AS ks FROM t;
        ALTER TYPE mood ADD VALUE 'b';
        CREATE VIEW unread AS SELECT id FROM u;
        CREATE VIEW direct AS SELECT k AS m FROM t;
        ALTER TYPE mood ADD VALUE 'c';
        CREATE VIEW cast_to AS SELECT 'a'::mood AS m FROM u;
        ALTER TYPE mood ADD VALUE 'd';
        CREATE VIEW called AS SELECT f(id) AS m FROM u;
        ALTER TYPE mood ADD VALUE 'e';
        CREATE VIEW element AS SELECT ks[1] AS m FROM lists;
        ALTER TYPE mood ADD VALUE 'g';");
    let read = |view: &str| {
        let sql = format!("SELECT m FROM {view}");
        let columns = analyze_select(&sql, "postgres", Some(&c)).unwrap();
        columns[0].python_type.clone().unwrap()
    };
    assert_eq!(read("direct"), "typing.Literal['a', 'b']");
    assert_eq!(read("cast_to"), "typing.Literal['a', 'b', 'c']");
    assert_eq!(read("called"), "typing.Literal['a', 'b', 'c', 'd']");
    assert_eq!(read("element"), "typing.Literal['a', 'b', 'c', 'd', 'e']");
    assert_eq!(
        table(&c, "t").unwrap()[1].python_type.as_deref(),
        Some("typing.Literal['a', 'b', 'c', 'd', 'e', 'g']")
    );
}

#[test]
fn a_view_follows_types_to_the_values_added_before_it() {
    let read = |schema: &str, view: &str| {
        let c = pg(&format!(
            "CREATE SCHEMA s; CREATE TABLE u (id INT); CREATE TYPE mood AS ENUM ('a');
            CREATE TABLE t (id INT, name TEXT, k mood); {schema} CREATE VIEW v AS {view};"
        ));
        let columns = analyze_select("SELECT m FROM v", "postgres", Some(&c)).unwrap();
        columns[0].python_type.clone()
    };
    let add = "CREATE VIEW w AS SELECT 1 AS o; ALTER TYPE mood ADD VALUE 'b';";
    let both = Some("typing.Literal['a', 'b']".to_string());
    for (schema, view) in [
        ("CREATE TABLE r (x t);", "SELECT (x).k AS m FROM r"),
        (
            "CREATE TYPE pair AS (p mood);",
            "SELECT (NULL::pair).p AS m FROM u",
        ),
        (
            "CREATE TYPE pair AS (p mood); CREATE TYPE nest AS (n pair);",
            "SELECT ((NULL::nest).n).p AS m FROM u",
        ),
        ("CREATE DOMAIN d AS mood;", "SELECT 'a'::d AS m FROM u"),
        (
            "CREATE FUNCTION g() RETURNS SETOF t LANGUAGE sql AS 'SELECT 1';",
            "SELECT k AS m FROM g()",
        ),
    ] {
        assert_eq!(read(&format!("{schema} {add}"), view), both, "{view}");
    }
    let later = format!("{add} CREATE TYPE pair AS (p mood);");
    assert_eq!(read(&later, "SELECT (NULL::pair).p AS m FROM u"), both);
    let function = "CREATE FUNCTION g(TEXT) RETURNS INT LANGUAGE sql AS 'SELECT 1';";
    let dropped = format!("{function} {add} DROP FUNCTION g(TEXT);");
    assert_eq!(read(&dropped, "SELECT g(name) AS m FROM t"), None);
    let moved = "CREATE TABLE q (k s.mood); CREATE VIEW n AS SELECT k FROM q;
        CREATE TYPE s.mood AS ENUM ('a'); CREATE VIEW w AS SELECT 1 AS o;
        ALTER TYPE s.mood ADD VALUE 'b';";
    assert_eq!(
        read(moved, "SELECT array_agg(k) AS m FROM n").as_deref(),
        Some("list[typing.Literal['a', 'b']]")
    );
}

#[test]
fn values_added_to_a_large_enum_keep_their_place() {
    let labels = large_enum(
        "ALTER TYPE e ADD VALUE 'x'; ALTER TYPE e ADD VALUE 'x'; ALTER TYPE e ADD VALUE 'l3';
        ALTER TYPE e ADD VALUE 'y' BEFORE 'l0'; ALTER TYPE e ADD VALUE 'z' AFTER 'l1';",
    )
    .unwrap();
    assert_eq!(labels.len(), 68);
    assert_eq!(labels[..4], ["y", "l0", "l1", "z"]);
    assert_eq!(labels[67], "x");
    let renamed = large_enum(
        "ALTER TYPE e ADD VALUE 'x'; ALTER TYPE e RENAME VALUE 'x' TO 'w'; ALTER TYPE e ADD VALUE 'x';",
    )
    .unwrap();
    assert_eq!(renamed[65..], ["w", "x"]);
    let unrelated = large_enum(
        "ALTER TYPE e ADD VALUE 'x'; DROP INDEX ix; DROP SCHEMA s; DROP DOMAIN d;
        ALTER TYPE e ADD VALUE IF NOT EXISTS 'x';",
    )
    .unwrap();
    assert_eq!(unrelated[65..], ["x"]);
    for change in [
        "DROP TYPE e",
        "DROP DOMAIN e",
        "DROP SCHEMA public",
        "ALTER TYPE e SET SCHEMA other",
    ] {
        let labels = large_enum(&format!(
            "ALTER TYPE e ADD VALUE 'x'; {change}; {{create}} ALTER TYPE e ADD VALUE 'x';"
        ))
        .unwrap();
        assert_eq!(labels[65..], ["x"], "{change}");
    }
}

#[test]
fn an_alter_it_cannot_follow_leaves_the_table_and_its_children_unknown() {
    let (c, skipped) = load_schema_with_skipped(
        "CREATE TABLE t (a int); CREATE TABLE c () INHERITS (t); ALTER TABLE t SWAP WITH u;",
        "postgres",
    );
    assert!(unknown_shape(&c, "t") && unknown_shape(&c, "c"));
    assert_eq!(skipped, [("table", "t".to_string())]);
}

fn missing_on_insert(schema: &str, dialect: &str, insert: &str) -> Vec<String> {
    let (_, diagnostics) = analyze_with_diagnostics(insert, dialect, Some(&load(schema, dialect)));
    diagnostics
        .iter()
        .filter(|d| d.rule == Rule::InsertMissingColumn)
        .map(|d| d.message.clone())
        .collect()
}

#[test]
fn sqlite_autoincrement_on_a_column_that_is_not_the_rowid_is_a_default() {
    let insert = "INSERT INTO t (b) VALUES (1)";
    assert!(missing_on_insert(
        "CREATE TABLE t (a INT PRIMARY KEY AUTOINCREMENT NOT NULL, b INT)",
        "sqlite",
        insert
    )
    .is_empty());
    assert_eq!(
        missing_on_insert(
            "CREATE TABLE t (a INT PRIMARY KEY NOT NULL, b INT)",
            "sqlite",
            insert
        ),
        ["INSERT into `t` leaves out `a`, which is NOT NULL and has no default"]
    );
}

#[test]
fn checks_of_a_column_and_a_repeated_column_narrow_each_other() {
    let c = pg(
        "CREATE TABLE t (a INT CHECK (a IN (1, 2)) CHECK (a IN (2, 3)), \
         a INT CHECK (a IN (2, 4)), b INT, PRIMARY KEY (a, c, (b)))",
    );
    let columns = table(&c, "t").unwrap();
    assert_eq!(spelled(&columns), ["a:INT", "b:INT"]);
    assert_eq!(
        infer_type("SELECT a FROM t", "postgres", Some(&c)).as_deref(),
        Some("tuple[typing.Literal[2]]")
    );
    assert_eq!(not_null(&columns), [true, false]);
}

#[test]
fn a_count_of_non_nulls_reads_either_way_round() {
    for (check, alone, together) in [
        ("0 < num_nonnulls(a, b)", false, true),
        ("1 <= num_nonnulls(a, b)", false, true),
        ("1 = num_nonnulls(a, b)", false, true),
        ("num_nonnulls(a, b) > 0", false, true),
        ("(b IS NOT NULL) OR (a IS NOT NULL)", false, true),
        ("num_nulls(a, b) = 0", true, true),
        ("1 > num_nonnulls(a, b)", false, false),
        ("1 >= num_nonnulls(a, b)", false, false),
        ("num_nonnulls(a, b) = a", false, false),
        ("num_nonnulls(*) = 1", false, false),
        ("current_date > 0", false, false),
    ] {
        let c = pg(&format!("CREATE TABLE t (a INT, b INT, CHECK ({check}))"));
        let found =
            analyze_select("SELECT a, COALESCE(a, b) FROM t", "postgres", Some(&c)).unwrap();
        assert_eq!(not_null(&found), [alone, together], "{check}");
    }
}

#[test]
fn alter_and_drop_read_past_if_exists_only_and_materialized() {
    let c = pg("CREATE SCHEMA app; CREATE TABLE app.\"Users\" (id int);
        CREATE TABLE app.t (id int);
        ALTER TABLE IF EXISTS ONLY app.\"Users\" OWNER TO me;
        ALTER TABLE IF EXISTS ONLY app.t SET SCHEMA other;
        CREATE MATERIALIZED VIEW v AS SELECT 1 AS n;
        DROP MATERIALIZED VIEW IF EXISTS v CASCADE;");
    assert_eq!(spelled(&table(&c, "app.\"Users\"").unwrap()), ["id:INT"]);
    assert!(table(&c, "app.t").is_none());
    assert!(!defines(&c, "v"));
}

#[test]
fn rarer_create_statements() {
    let c = pg("CREATE TABLE parent (k int) PARTITION BY LIST (k);
        CREATE TABLE p PARTITION OF parent DEFAULT;
        CREATE OR REPLACE;
        CREATE SCHEMA s;
        CREATE FUNCTION IF NOT EXISTS s.f() RETURNS int LANGUAGE sql AS 'select 1';");
    assert_eq!(cols(&c, "p"), ["k:INT"]);
    assert_eq!(
        analyze_select("SELECT s.f()", "postgres", Some(&c)).unwrap()[0].python_type,
        None
    );
    let c = load(
        "CREATE VIRTUAL TABLE v USING fts5(a(b), c);
        CREATE TABLE t (a int NOT NULL);
        CREATE TRIGGER IF NOT EXISTS x BEFORE INSERT ON t FOR EACH ROW BEGIN END;",
        "sqlite",
    );
    assert_eq!(spelled(&columns(&c, "sqlite", "v").unwrap()), ["a:", "c:"]);
    let c = load(
        "CREATE TABLE t (a int NOT NULL, b int);
        CREATE TRIGGER IF NOT EXISTS x BEFORE INSERT ON t FOR EACH ROW SET NEW.a = 1;",
        "mysql",
    );
    let (_, diagnostics) =
        analyze_with_diagnostics("INSERT INTO t (b) VALUES (1)", "mysql", Some(&c));
    assert!(diagnostics
        .iter()
        .all(|d| d.rule != Rule::InsertMissingColumn));
}

fn python_types(schema: &str, query: &str) -> Vec<Option<String>> {
    analyze_select(query, "postgres", Some(&pg(schema)))
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.python_type)
        .collect()
}

#[test]
fn labels_keep_quotes_backslashes_and_control_characters() {
    let labels = "('it''s', 'a\\b', 'line\nbreak', 'a\rb', 'c\td', '\u{1}', 'x')";
    for schema in [
        format!("CREATE TYPE e AS ENUM {labels}; CREATE TABLE t (m e NOT NULL);"),
        format!("CREATE TABLE t (m text NOT NULL CHECK (m IN {labels}));"),
    ] {
        let types = python_types(&schema, "SELECT m FROM t WHERE m <> 'x'");
        assert_eq!(
            types,
            [Some(
                r"typing.Literal['it\'s', 'a\\b', 'line\nbreak', 'a\rb', 'c\td', '\x01']"
                    .to_string()
            )]
        );
    }
}

#[test]
fn checks_narrow_integers_and_leave_mixed_values_alone() {
    let types = python_types(
        "CREATE TABLE t (
            a int NOT NULL CHECK (a IN (1, -2)),
            b text NOT NULL CHECK (b IN ('1', 'x')),
            c int NOT NULL CHECK (c IN (1, 'a'))
        );",
        "SELECT a, a + 1 AS n, b, c FROM t",
    );
    assert_eq!(
        types,
        [
            Some("typing.Literal[1, -2]".to_string()),
            Some("int".to_string()),
            Some("typing.Literal['1', 'x']".to_string()),
            Some("int".to_string()),
        ]
    );
}

type Loaded = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

#[rustfmt::skip]
const LOADED: &[Loaded] = &[
    ("postgres", "CREATE TABLE p (id int PRIMARY KEY); CREATE TABLE t (a int REFERENCES p, b int); ALTER TABLE t DROP COLUMN b", "t", &["a:INT"]),
    ("postgres", "CREATE TABLE p (a int); CREATE TABLE t () INHERITS (p); ALTER TABLE t RENAME COLUMN a TO b; ALTER TABLE p ALTER COLUMN a SET NOT NULL", "t", &["b:INT"]),
    ("postgres", "CREATE VIEW b AS SELECT x FROM missing; CREATE VIEW t AS SELECT * FROM b", "t", &["x:?"]),
    ("postgres", "CREATE TABLE t AS SELECT CASE WHEN random() > 0.5 THEN 1 ELSE 2 END AS n", "t", &["n:INT"]),
    ("postgres", "CREATE TABLE t (id INT, at DATE, CONSTRAINT c CHECK (id > 0) NO INHERIT) PARTITION BY RANGE (at) WITH (fillfactor = 70) TABLESPACE fast", "t", &["id:INT", "at:DATE"]),
    ("postgres", "CREATE TABLE t (id INT, at DATE, EXCLUDE USING gist (at WITH =) WHERE (id > 0)) PARTITION BY RANGE (at) WITH (fillfactor = 70) TABLESPACE fast", "t", &["id:INT", "at:DATE"]),
    ("postgres", "CREATE TABLE t (a int); CREATE INDEX ON", "t", &["a:INT"]),
    ("postgres", "CREATE TABLE t (a int); CREATE POLICY p ON nowhere USING (true); CREATE POLICY q; ALTER POLICY r RENAME", "t", &["a:INT", "skipped statement CREATE POLICY q", "skipped statement ALTER POLICY r RENAME"]),
    ("postgres", "CREATE TABLE t (a int); CREATE FUNCTION; CREATE VIEW", "t", &["a:INT", "skipped view "]),
    ("postgres", "CREATE TABLE t (a int); ALTER TABLE nowhere ALTER CONSTRAINT c NOT ENFORCED", "t", &["a:INT"]),
    ("mysql", "CREATE TABLE t (a int, b int, CHECK (a > 0) NOT ENFORCED) PARTITION BY HASH (a) PARTITIONS 4", "t", &["a:INT", "b:INT"]),
    ("postgres", "CREATE TABLE t (id INT, at DATE, CONSTRAINT c UNIQUE NULLS NOT DISTINCT (id) WITH (fillfactor = 1)) PARTITION BY RANGE (at) WITH (fillfactor = 70) TABLESPACE fast", "t", &["id:INT", "at:DATE"]),
    ("mysql", "CREATE TABLE t LIKE nowhere", "t", &["*", "skipped table t"]),
    ("mysql", "CREATE TABLE t (x int); RENAME TABLE t TO", "t", &["x:INT"]),
    ("sqlite", "CREATE VIRTUAL TABLE t USING rtree(id, +, b)", "t", &["*", "skipped table t"]),
    ("sqlite", "CREATE VIRTUAL TABLE t USING rtree(id, 123, b)", "t", &["*", "skipped table t"]),
];

fn loaded(dialect: &str, ddl: &str, name: &str) -> Vec<String> {
    let (schema, skipped) = load_schema_with_skipped(ddl, dialect);
    let columns =
        columns(&schema, dialect, name).map_or_else(|| vec!["*".to_string()], |c| spelled(&c));
    let skipped = skipped
        .iter()
        .map(|(kind, name)| format!("skipped {kind} {name}"));
    columns.into_iter().chain(skipped).collect()
}

#[test]
fn each_schema_loads_what_its_statements_define() {
    let failures: Vec<String> = LOADED
        .iter()
        .filter_map(|&(dialect, ddl, name, expected)| {
            let actual = loaded(dialect, ddl, name);
            (actual != expected)
                .then(|| format!("    ({dialect:?}, {ddl:?}, {name:?}, &{actual:?}),"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_change_to_a_builtin_relation_ends_with_its_schema() {
    let class = "pg_catalog.pg_class";
    let before = cols(&pg(""), class);
    let altered = pg("ALTER TABLE pg_catalog.pg_class ADD COLUMN x int;");
    assert_eq!(cols(&altered, class).len(), before.len() + 1);
    assert_eq!(cols(&pg(""), class), before);
}

#[test]
fn builtin_relations_read_no_type_of_the_schema() {
    let builtin = concat!(
        include_str!("../src/catalog/builtin_catalog.sql"),
        include_str!("../src/catalog/pg_catalog_views.sql")
    );
    let words: BTreeSet<&str> = builtin
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .collect();
    let domains: String = words
        .iter()
        .map(|word| format!("CREATE DOMAIN \"{word}\" AS point;"))
        .collect();
    let relations: Vec<&str> = builtin
        .split("CREATE TABLE ")
        .skip(1)
        .filter_map(|table| table.split_whitespace().next())
        .collect();
    let copies: String = relations
        .iter()
        .enumerate()
        .map(|(i, name)| format!("CREATE TABLE copy{i} (LIKE {name});"))
        .collect();
    let (plain, shadowed) = (pg(""), pg(&(domains + &copies)));
    assert!(!relations.is_empty());
    for (i, name) in relations.iter().enumerate() {
        assert_eq!(cols(&shadowed, &format!("copy{i}")), cols(&plain, name));
    }
}

#[test]
fn a_view_whose_query_no_longer_matches_has_unknown_nullability() {
    let start = "CREATE TABLE t (a INTEGER NOT NULL, b INTEGER NOT NULL);\n\
                 CREATE VIEW v AS SELECT a, 1 AS one FROM t;\n";
    let cases = [
        "ALTER TABLE t RENAME COLUMN a TO old; ALTER TABLE t RENAME COLUMN b TO a;\n\
         ALTER TABLE t ALTER COLUMN old DROP NOT NULL;",
        "ALTER TABLE t RENAME TO u; CREATE TABLE t (a INTEGER NOT NULL);\n\
         ALTER TABLE u ALTER COLUMN a DROP NOT NULL;",
        "ALTER TABLE t ADD COLUMN c TEXT STORAGE external;\n\
         ALTER TABLE t DROP COLUMN IF EXISTS a;",
        "ALTER TABLE t ADD COLUMN c TEXT STORAGE external;\n\
         ALTER TABLE t ALTER COLUMN a DROP NOT NULL;",
    ];
    for change in cases {
        let found = columns(&pg(&format!("{start}{change}")), "postgres", "v").unwrap_or_default();
        let nulls: Vec<_> = found.iter().map(|c| c.nullability).collect();
        assert_eq!(nulls, [Nullability::Unknown; 2], "{change}");
    }
}

#[test]
fn a_loss_reaches_a_view_through_renames_and_moves() {
    let table = "CREATE TABLE t (a INTEGER NOT NULL, b INTEGER NOT NULL);\n";
    let cases = [
        "CREATE VIEW v AS SELECT a FROM t; CREATE VIEW w AS SELECT a FROM v;\n\
         ALTER VIEW v RENAME TO vv; ALTER TABLE t ALTER a DROP NOT NULL;",
        "CREATE VIEW w AS SELECT a FROM t; CREATE SCHEMA s;\n\
         ALTER TABLE t SET SCHEMA s; ALTER TABLE s.t ALTER a DROP NOT NULL;",
        "CREATE SCHEMA app; SET search_path = app, public; CREATE VIEW public.w AS SELECT a FROM t;\n\
         CREATE TABLE app.t (a INTEGER NOT NULL); SET search_path = public;\n\
         ALTER TABLE public.t ALTER a DROP NOT NULL;",
        "CREATE TABLE c () INHERITS (t); CREATE VIEW w AS SELECT a FROM c;\n\
         ALTER TABLE t RENAME a TO old; ALTER TABLE t RENAME b TO a;\n\
         ALTER TABLE t ALTER old DROP NOT NULL;",
        "CREATE VIEW w AS SELECT a FROM t; ALTER TABLE t RENAME TO u; ALTER TABLE u RENAME TO t;\n\
         ALTER TABLE t ALTER a DROP NOT NULL;",
    ];
    for change in cases {
        let found = columns(&pg(&format!("{table}{change}")), "postgres", "w").unwrap_or_default();
        let nulls: Vec<_> = found.iter().map(|c| c.nullability).collect();
        assert_eq!(nulls, [Nullability::Unknown], "{change}");
    }
}

#[test]
fn views_over_a_changed_table_leave_room_for_later_statements() {
    use std::fmt::Write as _;

    let listed: Vec<String> = (0..40).map(|i| format!("c{i}")).collect();
    let mut schema = format!(
        "CREATE TABLE t ({} INTEGER NOT NULL);\n",
        listed.join(" INTEGER NOT NULL, ")
    );
    for view in 0..100 {
        let _ = writeln!(
            schema,
            "CREATE VIEW v{view} AS SELECT {} FROM t;",
            listed.join(&" ".repeat(50)).replace("  c", ", c")
        );
    }
    for column in &listed {
        let _ = writeln!(schema, "ALTER TABLE t ALTER {column} DROP NOT NULL;");
    }
    schema.push_str("CREATE TABLE z (a INTEGER NOT NULL);");
    let found = columns(&pg(&schema), "postgres", "z").unwrap_or_default();
    assert_eq!(
        found.iter().map(|c| c.nullability).collect::<Vec<_>>(),
        [Nullability::NonNull]
    );
}

#[test]
fn a_view_sees_the_types_of_its_place_in_the_script() {
    let script = |steps: &[(&str, &str)]| {
        let mut sql = String::from(
            "CREATE SCHEMA s; CREATE TABLE t (a dom); CREATE VIEW first AS SELECT a FROM t;",
        );
        sql += "CREATE FUNCTION f() RETURNS dom LANGUAGE sql AS 'select 1';";
        sql += "CREATE FUNCTION g(x dom) RETURNS TABLE (b dom) LANGUAGE sql AS 'select 1';";
        for (i, (step, _)) in steps.iter().enumerate() {
            sql += &format!("{step}; CREATE VIEW public.v{i} AS SELECT a, f() AS f FROM t;");
            sql += &format!("CREATE VIEW public.w{i} AS SELECT b FROM g(NULL);");
        }
        let c = pg(&sql);
        for (i, (step, expected)) in steps.iter().enumerate() {
            let found = cols(&c, &format!("v{i}"));
            let columns = [format!("a:{expected}"), format!("f:{expected}")];
            assert_eq!(found, columns, "{step}");
            let found = cols(&c, &format!("w{i}"));
            assert_eq!(found, [format!("b:{expected}")], "{step}");
        }
    };
    script(&[
        ("SELECT 1", "DOM"),
        ("CREATE DOMAIN dom AS int", "INT"),
        ("DROP DOMAIN dom", "DOM"),
        ("CREATE DOMAIN s.dom AS text", "DOM"),
        ("SET search_path TO s, public", "TEXT"),
        ("CREATE DOMAIN public.dom AS int", "TEXT"),
        ("SET search_path TO public", "INT"),
        ("SET search_path TO pg_catalog, s, public", "TEXT"),
    ]);
    script(&[
        ("CREATE DOMAIN base AS int", "DOM"),
        ("CREATE DOMAIN dom AS base", "INT"),
        ("DROP DOMAIN base", "BASE"),
        ("CREATE TYPE base AS (l int)", "BASE"),
        ("ALTER TYPE base RENAME TO other", "BASE"),
        ("CREATE DOMAIN base AS text", "TEXT"),
        ("DROP DOMAIN dom", "DOM"),
        ("CREATE DOMAIN dom AS base", "TEXT"),
    ]);
}

#[test]
fn a_view_sees_the_functions_of_its_place_in_the_script() {
    let c = pg("CREATE SCHEMA s;
        CREATE TABLE item (a int);
        CREATE TABLE s.item (b text);
        CREATE FUNCTION f() RETURNS SETOF item LANGUAGE sql AS 'select 1';
        CREATE FUNCTION g(x int) RETURNS int LANGUAGE sql AS 'select 1';
        CREATE FUNCTION g(x int, y int) RETURNS text LANGUAGE sql AS 'select 1';
        CREATE VIEW v0 AS SELECT * FROM public.f();
        SET search_path TO s, public;
        CREATE VIEW public.v1 AS SELECT * FROM public.f();
        DROP FUNCTION IF EXISTS public.g(text);
        CREATE VIEW public.v2 AS SELECT public.g(1) AS one, public.g(1, 2) AS two;
        DROP FUNCTION public.g(int);
        CREATE VIEW public.v4 AS SELECT two, public.g(1, 2) AS again FROM public.v2;
        CREATE FUNCTION public.h() RETURNS int LANGUAGE sql AS 'select 1';
        SET search_path TO pg_catalog, s, public;
        CREATE VIEW public.v5 AS SELECT public.h() AS h;");
    assert_eq!(cols(&c, "v5"), ["h:INT"]);
    assert_eq!(cols(&c, "v0"), ["a:INT"]);
    assert_eq!(cols(&c, "v1"), ["b:TEXT"]);
    assert_eq!(cols(&c, "v2"), ["one:INT", "two:TEXT"]);
    assert_eq!(cols(&c, "v4"), ["two:TEXT", "again:TEXT"]);
}

#[test]
fn a_renamed_column_keeps_the_values_its_checks_prove() {
    let schema = "CREATE TABLE t (a text NOT NULL CONSTRAINT listed CHECK (a IN ('x', 'y')), n int, \
         CHECK (length(a) < n)); ALTER TABLE t RENAME COLUMN a TO b; ALTER TABLE t RENAME COLUMN n TO m;";
    let types = |change: &str| python_types(&format!("{schema} {change}"), "SELECT b FROM t");
    let listed = [Some("typing.Literal['x', 'y']".to_string())];
    assert_eq!(types(""), listed);
    assert_eq!(types("ALTER TABLE t DROP COLUMN m;"), listed);
    let dropped = types("ALTER TABLE t DROP CONSTRAINT listed;");
    assert_eq!(dropped, [Some("str".to_string())]);
}
