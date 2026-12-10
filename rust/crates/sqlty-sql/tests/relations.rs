//! Which tables and views complete after `FROM`: prefix, search path, schema and dialect.
//!
//! Two public functions answer, and they order differently on purpose: `complete` returns the
//! editor's list, sorted by label (system catalogs last), while `Schema::visible_relations_with_prefix`
//! is the catalog lookup behind it and lists relations in search-path order, so `app.users` comes
//! before `public.pg_users` there and after it in `complete`.

use sqlty_sql::analyzer::{
    complete, load_schema_with_skipped, CandidateKind, Columns, RelationRef, Schema,
};

fn load(sql: &str, dialect: &str) -> Schema {
    load_schema_with_skipped(sql, dialect).0
}

fn offered(schema: &Schema, dialect: &str, query: &str, limit: usize) -> Vec<String> {
    complete(query, query.len(), dialect, Some(schema), limit)
        .candidates
        .iter()
        .filter_map(|c| {
            let kind = match c.kind {
                CandidateKind::Table => "Table",
                CandidateKind::View => "View",
                _ => return None,
            };
            Some(match &c.detail {
                Some(schema) => format!("{schema}.{}:{kind}", c.label),
                None => format!("{}:{kind}", c.label),
            })
        })
        .collect()
}

fn pg(sql: &str) -> Schema {
    load(sql, "postgres")
}

#[test]
fn prefix_folds_like_the_catalog() {
    let c = pg(
        r#"CREATE TABLE Users (id int); CREATE TABLE "UserLog" (id int);
        CREATE TABLE usage (id int);"#,
    );
    let found = |prefix: &str| offered(&c, "postgres", &format!("SELECT * FROM {prefix}"), 10);
    assert_eq!(found("US"), ["public.usage:Table", "public.users:Table"]);
    assert_eq!(found("\"User"), ["public.\"UserLog\":Table"]);
    assert!(found("\"userl").is_empty());
}

#[test]
fn a_bare_prefix_follows_the_search_path() {
    let c = pg("CREATE SCHEMA app; SET search_path TO app, public;
        CREATE TABLE users (id int); CREATE TABLE public.users (id text);
        CREATE TABLE public.user_roles (id int); CREATE TABLE other.user_secrets (id int);");
    let found = |prefix: &str| offered(&c, "postgres", &format!("SELECT * FROM {prefix}"), 10);
    assert_eq!(
        found("user"),
        ["public.user_roles:Table", "app.users:Table"]
    );
    assert_eq!(found("pg_clas"), ["pg_catalog.pg_class:Table"]);
}

#[test]
fn visible_relations_list_the_path_first() {
    let c = pg("CREATE SCHEMA app; SET search_path TO app, public;
        CREATE TABLE users (id int); CREATE TABLE public.users (id text);
        CREATE TABLE public.pg_users (id int); CREATE TABLE public.user_roles (id int);
        CREATE TABLE public.pg_class (id int); CREATE TABLE other.user_secrets (id int);");
    let found = offered(&c, "postgres", "SELECT * FROM ", 4);
    assert_eq!(
        found,
        [
            "public.pg_users:Table",
            "public.user_roles:Table",
            "app.users:Table",
            "pg_catalog.pg_attrdef:Table"
        ]
    );
    assert_eq!(
        offered(&c, "postgres", "SELECT * FROM pg_cla", 10),
        ["pg_catalog.pg_class:Table"]
    );
    assert_eq!(
        offered(&c, "postgres", "SELECT * FROM USER", 10),
        ["public.user_roles:Table", "app.users:Table"]
    );
}

#[test]
fn a_schema_narrows_to_one_schema() {
    let c = pg(
        "CREATE TABLE users (id int); CREATE TABLE other.users (id int);
        CREATE TABLE other.user_secrets (id int); CREATE TABLE \"Other\".users (id int);",
    );
    let found = |from: &str| offered(&c, "postgres", &format!("SELECT * FROM {from}"), 10);
    assert_eq!(
        found("other.us"),
        ["other.user_secrets:Table", "other.users:Table"]
    );
    assert_eq!(found("OTHER.").len(), 2);
    assert_eq!(
        found("information_schema.col"),
        ["information_schema.columns:Table"]
    );
    assert!(found("col").is_empty());
}

#[test]
fn views_are_offered_beside_tables() {
    let c = pg(
        "CREATE TABLE ta (id int, name text); CREATE VIEW tv AS SELECT id FROM ta;
        CREATE TABLE tu (LIKE missing);",
    );
    assert_eq!(
        offered(&c, "postgres", "SELECT * FROM t", 10),
        ["public.ta:Table", "public.tu:Table", "public.tv:View"]
    );
}

#[test]
fn the_limit_caps_the_result() {
    let c = pg("CREATE TABLE zq1 (id int); CREATE TABLE zq2 (id int); CREATE TABLE zq3 (id int);");
    let found = |limit| complete("SELECT * FROM zq", 16, "postgres", Some(&c), limit);
    assert_eq!(found(2).candidates.len(), 2);
    assert!(found(2).incomplete);
    assert_eq!(found(3).candidates.len(), 3);
    assert!(!found(3).incomplete);
    assert!(found(0).candidates.is_empty());
    assert!(found(0).incomplete);
}

#[test]
fn other_dialects_have_no_schemas() {
    for dialect in ["mysql", "sqlite"] {
        let c = load(
            "CREATE TABLE Users (id INT); CREATE TABLE db.usage (id INT);",
            dialect,
        );
        assert_eq!(
            offered(&c, dialect, "SELECT * FROM db.`US", 10),
            ["usage:Table", "users:Table"],
            "{dialect}"
        );
        let columns = complete("SELECT u. FROM Users u", 9, dialect, Some(&c), 10);
        let labels: Vec<&str> = columns
            .candidates
            .iter()
            .map(|c| c.label.as_str())
            .collect();
        assert_eq!(labels, ["id"], "{dialect}");
    }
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
fn the_lookup_lists_the_path_first() {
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
fn the_lookup_narrows_to_one_schema() {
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
fn the_lookup_reads_views_and_unknown_shapes() {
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
