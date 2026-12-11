use crate::common::*;
use sqlty_python::queries::*;
use sqlty_sql::analyzer;

fn names(source: &str, format: Format) -> Vec<(String, String)> {
    split(source, format, "stem")
        .into_iter()
        .map(|query| (query.name, source[query.body].trim().to_string()))
        .collect()
}

#[test]
fn headers_of_each_format() {
    let pair = |name: &str, sql: &str| (name.to_string(), sql.to_string());
    let aiosql = "-- preamble\n-- name: get-user^\n-- doc\nSELECT 1;\n\n-- name: add!\nINSERT INTO t VALUES (1)";
    assert_eq!(
        names(aiosql, Format::Auto),
        [
            pair("get_user", "-- doc\nSELECT 1;"),
            pair("add", "INSERT INTO t VALUES (1)")
        ]
    );
    let sqlc = "-- name: GetUser :one\nSELECT 1;\n-- name: ListUsers :many\nSELECT 2;";
    assert_eq!(
        names(sqlc, Format::Auto),
        [pair("GetUser", "SELECT 1;"), pair("ListUsers", "SELECT 2;")]
    );
    let pugsql = "-- :name find_user :one\nSELECT 1";
    assert_eq!(names(pugsql, Format::Auto), [pair("find_user", "SELECT 1")]);
    assert_eq!(names("SELECT 1", Format::Auto), [pair("stem", "SELECT 1")]);
    assert_eq!(names(aiosql, Format::File)[0].0, "stem");
    assert!(
        names(sqlc, Format::Aiosql).is_empty(),
        "sqlc headers are not aiosql's"
    );
}

#[test]
fn placeholders_keep_their_length_and_skip_strings_and_casts() {
    let sql = "SELECT '@a', :u.x, x::pg.t, @@v -- @b\nWHERE sqlc.narg( 'n' ) = @name";
    assert_eq!(
        placeholders(sql, Format::Sqlc).0,
        "SELECT '@a', :u.x, x::pg.t, @@v -- @b\nWHERE :n               = :name"
    );
    assert_eq!(
        placeholders("SELECT sqlc.embed( u ), u.id FROM users u", Format::Sqlc),
        (
            "SELECT u.*            , u.id FROM users u".to_string(),
            Vec::new(),
            vec![(7..10, 19..20)],
            Vec::new()
        )
    );
    assert_eq!(
        placeholders(sql, Format::Aiosql).0,
        "SELECT '@a', :u_x, x::pg.t, @@v -- @b\nWHERE sqlc.narg( 'n' ) = @name"
    );
    assert_eq!(placeholders(sql, Format::Pugsql).0, sql);
}

#[test]
fn a_header_on_the_last_line_has_an_empty_body() {
    let source = "SELECT 0;\n-- name: last";
    let [query] = split(source, Format::Aiosql, "stem").try_into().unwrap();
    assert!(source[query.body].is_empty());
}

#[test]
fn rarer_formats_and_checks() {
    for name in Format::NAMES {
        assert!(name.parse::<Format>().is_ok(), "{name}");
    }
    assert!("nope".parse::<Format>().is_err());
    assert_eq!(
        placeholders("SELECT :u.id, :u.id", Format::Aiosql).1,
        [("u_id".to_string(), "u.id".to_string())]
    );
    let (schema, _) = analyzer::load_schema_with_skipped("CREATE TABLE t (a INT)", "postgres");
    let options = Options::new("postgres", Some(&schema), None, false).unwrap();
    let rules = only(&[Rule::UnparsedQuery]);
    let found = check_queries(
        "SELECT nope FROM t;\nSELECT * FROM t",
        Format::File,
        "q",
        &options,
        &rules,
    );
    assert!(found.is_empty(), "{found:?}");
    let options = Options::new("postgres", None, None, false).unwrap();
    let found = check_queries("SELEC", Format::File, "q", &options, &rules);
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn pgtyped_expansions_map_back_to_their_placeholder() {
    let source = "/**\n * @name AddUser\n * @param user -> (name, id)\n */\nINSERT INTO t AS x (name, id) VALUES :user RETURNING idd, x.id;\n/* @name Other */\nSELECT a FROM t WHERE a != :a! AND a = :b!\n/* @name Pair @param p -> (a!, b) */\nSELECT 1 WHERE :p!= :p!";
    let [add, other, pair]: [NamedQuery; 3] =
        split(source, Format::Auto, "stem").try_into().unwrap();
    assert_eq!(add.name, "AddUser");
    assert_eq!(
        add.sql,
        "INSERT INTO t AS x (name, id) VALUES (:user_name, :user_id) RETURNING idd, x.id;\n"
    );
    assert_eq!(
        add.renames,
        [
            ("user_name".to_string(), "user.name".to_string()),
            ("user_id".to_string(), "user.id".to_string())
        ]
    );
    let expansion = add.sql.find("(:").unwrap()..add.sql.find(") R").unwrap() + 1;
    let placeholder = source.find(":user").unwrap()..source.find(":user").unwrap() + 5;
    assert_eq!(add.file_span(expansion.clone()), placeholder);
    assert_eq!(
        add.file_span(expansion.start + 1..expansion.start + 3),
        placeholder
    );
    assert_eq!(other.sql, "SELECT a FROM t WHERE a != :a  AND a = :b \n");
    assert_eq!(pair.sql, "SELECT 1 WHERE (:p_a, :p_b)!= (:p_a, :p_b) ");
    let (schema, _) =
        analyzer::load_schema_with_skipped("CREATE TABLE t (id INT, name TEXT)", "postgres");
    let options = Options::new("postgres", Some(&schema), None, false).unwrap();
    let found = check_queries(
        source,
        Format::Pgtyped,
        "q",
        &options,
        &only(&[Rule::UnknownColumn]),
    );
    let idd = source.find("idd").unwrap();
    assert_eq!(found[0].span, idd..idd + 3, "{found:?}");
    let alias = source.find("x.id").unwrap();
    let found = definition(source, Format::Auto, alias, "postgres", Some(&schema), None);
    let declared = source.find("x (").unwrap();
    assert_eq!(
        found,
        Some(analyzer::Definition::Query(declared..declared + 1))
    );
}

#[test]
fn a_header_on_the_line_of_its_query_and_names_beside_an_expansion() {
    let schema_sql = "CREATE TABLE t (id INT, name TEXT)";
    let (schema, _) = analyzer::load_schema_with_skipped(schema_sql, "postgres");
    let options = Options::new("postgres", Some(&schema), None, false).unwrap();
    let source = "/* @name E @param p -> (a, b) */ SELECT nope, 'x', 1::int FROM t WHERE (id, name) = :p AND name = 'a'";
    let [query] = split(source, Format::Pgtyped, "q").try_into().unwrap();
    assert_eq!(
        query.sql,
        " SELECT nope, 'x', 1::int FROM t WHERE (id, name) = (:p_a, :p_b) AND name = 'a'"
    );
    let found = check_queries(
        source,
        Format::Pgtyped,
        "q",
        &options,
        &only(&[Rule::UnknownColumn]),
    );
    let nope = source.find("nope").unwrap();
    assert_eq!(found[0].span, nope..nope + 4);
    let definition = |at| {
        definition(
            source,
            Format::Pgtyped,
            at,
            "postgres",
            Some(&schema),
            Some(schema_sql),
        )
    };
    assert_eq!(definition(source.find(":p").unwrap() + 1), None);
    assert_eq!(
        definition(source.find("FROM t").unwrap() + 5),
        Some(analyzer::Definition::Schema(13..14))
    );
}
