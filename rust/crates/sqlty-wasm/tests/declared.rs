//! Row types and parameters a Go host declares, judged against a query's answer.

#![expect(clippy::expect_used, reason = "a bad declaration fails the test")]

use serde_json::{json, Value};
use sqlty_wasm::declared::{judge, Declared};

fn judged(answer: &Value, declared: &Value) -> (Vec<String>, Value) {
    let mut answer = answer.clone();
    let declared: Declared = serde_json::from_value(declared.clone()).expect("declared");
    judge(&mut answer, &declared, true, "");
    let found = answer["judged"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|j| {
            format!(
                "[{}] {}",
                j["rule"].as_str().unwrap_or_default(),
                j["message"].as_str().unwrap_or_default()
            )
        })
        .collect();
    (found, answer)
}

fn messages(answer: &Value, declared: &Value) -> Vec<String> {
    judged(answer, declared).0
}

fn go(name: &str, names: &[&str]) -> Value {
    json!({"name": name, "type": names[0], "base": names[0], "names": names, "full": names[0]})
}

fn answer(columns: &Value) -> Value {
    json!({"returns_rows": true, "columns": columns, "params": [], "diagnostics": [], "database": "PostgreSQL"})
}

fn column(name: &str, nullable: bool, types: &[&str]) -> Value {
    json!({"name": name, "sql_type": "BIGINT", "nullable": nullable, "types": types})
}

#[test]
fn nothing_declared_is_nothing_judged() {
    let (found, answered) = judged(&answer(&json!([])), &json!({}));
    assert_eq!((found, answered.get("judged")), (Vec::new(), None));
    let unknown = json!({"returns_rows": true, "columns": null});
    let row = json!({"row": {"name": "User", "value": go("R", &["int64"])}});
    assert_eq!(judged(&unknown, &row).1.get("judged"), None);
}

#[test]
fn no_rows_one_value_and_statements_without_rows() {
    let none = json!({"row": {"name": "sqlty.NoRows", "none": true}});
    let one = answer(&json!([column("id", false, &["int64", "int"])]));
    assert_eq!(
        messages(&one, &none),
        ["[column-count-mismatch] query returns 1 columns, but its row type is sqlty.NoRows"]
    );
    let statement = json!({"returns_rows": false, "columns": [], "params": []});
    assert_eq!(messages(&statement, &none), Vec::<String>::new());
    let value = json!({"row": {"name": "int32", "value": go("R", &["int32"])}});
    assert_eq!(
        messages(&statement, &value),
        ["[row-type-without-rows] statement returns no rows: use sqlty.NoRows for int32"]
    );
    assert_eq!(messages(&one, &value), ["[column-type-mismatch] column `id` is BIGINT in PostgreSQL, but R is int32: use int64 or int in Go"]);
    let two = answer(&json!([column("a", false, &[]), column("b", false, &[])]));
    assert_eq!(
        messages(&two, &value),
        ["[column-count-mismatch] query returns 2 columns, but its row type int32 is one value"]
    );
}

#[test]
fn struct_fields_match_columns_by_name() {
    let field = |name: &str, column: &str, tagged: bool| {
        let mut field = go(name, &["int64"]);
        field["column"] = json!(column);
        field["tagged"] = json!(tagged);
        field
    };
    let row = json!({"row": {"name": "User", "fields": [
        field("UserID", "UserID", false), field("Alias", "USER_ID", true), field("Other", "MissingOne", false), field("Exact", "Name", true),
    ]}});
    let columns = answer(&json!([
        column("user_id", false, &["int64"]),
        column("name", true, &["int64"]),
        column("extra", false, &["int64"])
    ]));
    let (found, answered) = judged(&columns, &row);
    assert_eq!(
        found,
        [
            "[column-name-mismatch] User.UserID is never scanned: Alias, after it, also matches column `user_id`",
            "[column-name-mismatch] User.Other matches no column of the query (looked for `missing_one`)",
            "[nullable-mismatch] column `name` can be NULL, but User.Exact is int64: use *int64",
            "[column-name-mismatch] column `extra` has no field in User",
        ]
    );
    assert_eq!(
        answered["scanned"],
        json!([{"field": 0, "nullable": false}, {"field": 1, "nullable": false}, {"field": 3, "nullable": true}])
    );
    let tagged = json!({"row": {"name": "User", "fields": [field("Missing", "nope", true)]}});
    assert_eq!(messages(&answer(&json!([])), &tagged), ["[column-name-mismatch] User.Missing matches no column of the query (looked for `nope`)"]);
    let star = answer(&json!([{"name": "*"}]));
    assert_eq!(messages(&star, &row), Vec::<String>::new());
}

#[test]
fn nullability_fixes_edit_the_declaration() {
    let mut field = go("Name", &["string"]);
    field["column"] = json!("name");
    field["at"] = json!(40);
    let row = |field: &Value| json!({"row": {"name": "User", "fields": [field]}});
    let (_, answered) = judged(
        &answer(&json!([column("name", true, &["string"])])),
        &row(&field),
    );
    assert_eq!(
        answered["judged"][0]["fix"],
        json!([{"start": 40, "end": 40, "replacement": "*", "title": "Change User.Name to *string"}])
    );
    field["pointer"] = json!(true);
    field["nullable"] = json!(true);
    field["type"] = json!("*string");
    field["star"] = json!([40, 41]);
    let (found, answered) = judged(
        &answer(&json!([column("name", false, &["string"])])),
        &row(&field),
    );
    assert_eq!(
        found,
        ["[redundant-optional] column `name` is never NULL: User.Name can be string"]
    );
    assert_eq!(
        answered["judged"][0]["fix"],
        json!([{"start": 40, "end": 41, "replacement": "", "title": "Change User.Name to string"}])
    );
    field.as_object_mut().map(|f| f.remove("star"));
    let (_, answered) = judged(
        &answer(&json!([column("name", false, &["string"])])),
        &row(&field),
    );
    assert_eq!(answered["judged"][0]["fix"], json!([]));
}

#[test]
fn configured_types_and_what_a_field_accepts() {
    let configured = |configured: &str| {
        answer(
            &json!([{"name": "id", "sql_type": "UUID", "nullable": false, "configured": configured, "types": ["string"]}]),
        )
    };
    let value = |field: Value| json!({"row": {"name": "T", "value": field}});
    let mut uuid = go("R", &["uuid.UUID", "[16]byte"]);
    uuid["full"] = json!("github.com/google/uuid.UUID");
    assert_eq!(
        messages(
            &configured("github.com/google/uuid.UUID"),
            &value(uuid.clone())
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        messages(&configured("[16]byte"), &value(uuid.clone())),
        Vec::<String>::new()
    );
    assert_eq!(
        messages(&configured("example.com/ids.ID"), &value(uuid.clone())),
        ["[column-type-mismatch] column `id` is ids.ID in [types], but R is uuid.UUID"]
    );
    assert_eq!(
        messages(
            &configured("ID"),
            &value(json!({"name": "R", "type": "any", "base": "any", "interface": true}))
        ),
        Vec::<String>::new()
    );
    let scanner = json!({"name": "R", "type": "Money", "base": "Money", "custom": true});
    assert_eq!(
        messages(
            &answer(&json!([column("id", false, &["int64"])])),
            &value(scanner)
        ),
        Vec::<String>::new()
    );
}

#[test]
fn composites_unwrap_arrays_and_match_exported_fields_in_order() {
    let composite = |sql_type: &str, fields: Value| {
        answer(
            &json!([{"name": "home", "sql_type": sql_type, "nullable": false, "fields": fields}]),
        )
    };
    let city = json!([{"name": "city", "sql_type": "TEXT", "nullable": true, "types": ["string"]}]);
    let mut address = go("R", &["Address", "struct{City string}"]);
    address["exported"] = json!([go("City", &["string"])]);
    let value = |field: &Value| json!({"row": {"name": "T", "value": field}});
    assert_eq!(
        messages(&composite("address", city.clone()), &value(&address)),
        ["[nullable-mismatch] column `home.city` can be NULL, but Address.City is string: use *string"]
    );
    let mut list = go("R", &["[]Address", "[]Address"]);
    list["elem"] = address.clone();
    assert_eq!(
        messages(&composite("ARRAY<address>", city.clone()), &value(&list)).len(),
        1
    );
    assert_eq!(
        messages(&composite("ARRAY<address>", city.clone()), &value(&address)),
        ["[column-type-mismatch] column `home` is ARRAY<address> in PostgreSQL, but R is Address: use a struct of its fields, string or []byte in Go"]
    );
    assert_eq!(
        messages(
            &composite("address", city.clone()),
            &value(&go("R", &["string"]))
        ),
        Vec::<String>::new()
    );
    let two = json!([city[0], {"name": "zip", "sql_type": "TEXT", "nullable": false, "types": ["string"]}]);
    assert_eq!(
        messages(&composite("address", two), &value(&address)),
        ["[column-count-mismatch] composite address has 2 fields, but Address has 1 exported fields, scanned in order"]
    );
}

#[test]
fn rows_a_library_scans_by_field_name() {
    let library = |judged: bool, slice: Option<bool>| json!({"name": "sqlx", "example": "fieldname", "judged": judged, "slice": slice});
    let fields = |judged: bool| {
        let mut id = go("ID", &["string"]);
        id["column"] = json!("id");
        json!({"row": {"name": "User", "fields": [id], "library": library(judged, None)}})
    };
    let columns = answer(&json!([
        column("id", false, &["int64"]),
        column("name", false, &["string"])
    ]));
    assert_eq!(
        messages(&columns, &fields(true)),
        [
            "[column-type-mismatch] column `id` is BIGINT in PostgreSQL, but User.ID is string: use int64 in Go",
            "[column-name-mismatch] column `name` has no field in User, as sqlx names fields (`fieldname`)",
        ]
    );
    assert_eq!(messages(&columns, &fields(false)).len(), 1);
    assert_eq!(
        messages(&answer(&json!([{"name": "*"}])), &fields(true)),
        Vec::<String>::new()
    );
    let statement = json!({"returns_rows": false, "columns": [], "params": []});
    assert_eq!(messages(&statement, &fields(true)), Vec::<String>::new());
    let not_slice = json!({"row": {"name": "User", "library": library(true, Some(false))}});
    assert_eq!(
        messages(&columns, &not_slice),
        ["[column-count-mismatch] sqlx.Select scans rows into a slice, not User"]
    );
    let value = |judged: bool| json!({"row": {"name": "int32", "value": go("R", &["int32"]), "library": library(judged, Some(true))}});
    let one = answer(&json!([column("id", false, &["int64"])]));
    assert_eq!(messages(&one, &value(true)), ["[column-type-mismatch] column `id` is BIGINT in PostgreSQL, but int32 is int32: use int64 in Go"]);
    assert_eq!(messages(&one, &value(false)), Vec::<String>::new());
    assert_eq!(
        messages(&columns, &value(true)),
        ["[column-count-mismatch] query returns 2 columns, but sqlx scans one value into int32"]
    );
    assert_eq!(messages(&columns, &value(false)), Vec::<String>::new());
}

#[test]
fn plain_calls_count_their_arguments() {
    let query = |dialect: &str, params: Value| json!({"returns_rows": false, "columns": [], "params": params, "diagnostics": [{"rule": "unknown-table"}], "dialect": dialect});
    let numbered = query(
        "postgres",
        json!([{"index": 1}, {"index": 2}, {"index": 1}]),
    );
    let named = query("postgres", json!([{"index": 1, "name": "id"}]));
    let call = |args: Value, named: bool| json!({"call": {"args": args, "named": named}});
    assert_eq!(
        messages(&numbered, &call(json!(1), false)),
        ["[param-count-mismatch] query takes 2 parameters, 1 given"]
    );
    assert_eq!(
        messages(&numbered, &call(json!(2), false)),
        Vec::<String>::new()
    );
    assert_eq!(
        messages(&numbered, &call(Value::Null, false)),
        Vec::<String>::new()
    );
    assert_eq!(
        messages(&numbered, &call(Value::Null, true)),
        ["[param-count-mismatch] sqlx's Named functions bind :name placeholders, but the query numbers its parameters"]
    );
    assert_eq!(
        messages(&named, &call(Value::Null, true)),
        Vec::<String>::new()
    );
    assert_eq!(
        messages(&named, &call(json!(1), false)),
        ["[param-count-mismatch] the query has :name placeholders, which only sqlx's Named functions bind"]
    );
    let sqlite = query("sqlite", json!([{"index": 1, "name": "id"}]));
    assert_eq!(
        messages(&sqlite, &call(json!(5), false)),
        Vec::<String>::new()
    );
    let mut unchecked = numbered;
    let declared: Declared = serde_json::from_value(call(json!(1), false)).expect("declared");
    judge(&mut unchecked, &declared, false, "");
    assert_eq!(
        (&unchecked["diagnostics"], unchecked.get("judged")),
        (&json!([]), None)
    );
}

#[test]
fn parameters_of_p() {
    let params = |params: Value| json!({"returns_rows": false, "columns": [], "params": params, "diagnostics": [], "database": "PostgreSQL"});
    let param = |index: u64, types: Value, configured: Value| json!({"index": index, "sql_type": "BIGINT", "types": types, "configured": configured, "placeholder": format!("${index}")});
    let signature =
        |params: Value| json!({"signature": {"name": "func(id string)", "params": params}});
    let id = go("id", &["string"]);
    assert_eq!(
        messages(&params(json!([])), &json!({"signature": {"name": "int"}})),
        ["[params-type-mismatch] P of sqlty.SQL is int, not a func type such as func(id int64)"]
    );
    assert_eq!(
        messages(
            &params(json!([param(2, json!(["int64"]), Value::Null)])),
            &signature(json!([id]))
        ),
        ["[param-count-mismatch] query takes 2 parameters, but P func(id string) has 1"]
    );
    assert_eq!(
        messages(&params(json!([param(1, json!(["int64"]), Value::Null), param(0, json!([]), Value::Null)])), &signature(json!([id]))),
        ["[param-type-mismatch] parameter $1 is BIGINT in PostgreSQL, but `id` in P is string: use int64 in Go"]
    );
    assert_eq!(
        messages(
            &params(json!([param(
                1,
                json!(["string"]),
                json!("example.com/t.Token")
            )])),
            &signature(json!([id]))
        ),
        ["[param-type-mismatch] parameter $1 is t.Token in [types], but `id` in P is string"]
    );
    assert_eq!(
        messages(
            &params(json!([param(1, json!(["string"]), json!("string"))])),
            &signature(json!([id]))
        ),
        Vec::<String>::new()
    );
    let mut rejected = params(json!([param(2, json!([]), Value::Null)]));
    rejected["diagnostics"] = json!([{"rule": "rejected-query"}]);
    assert_eq!(
        messages(&rejected, &signature(json!([id]))),
        Vec::<String>::new()
    );
}

#[test]
fn a_tagged_field_matches_its_exact_name_and_accepted_types_pass() {
    let mut exact = go("Exact", &["int64"]);
    exact["column"] = json!("Name");
    exact["tagged"] = json!(true);
    let row = json!({"row": {"name": "User", "fields": [exact]}});
    let (found, answered) = judged(
        &answer(&json!([{"name": "Name", "types": ["int64"]}])),
        &row,
    );
    assert_eq!(
        (found, &answered["scanned"]),
        (Vec::<String>::new(), &json!([]))
    );
    let params = json!({"returns_rows": false, "columns": [], "params": [{"index": 1, "types": ["string"], "placeholder": "$1"}]});
    let signature =
        json!({"signature": {"name": "func(id string)", "params": [go("id", &["string"])]}});
    assert_eq!(messages(&params, &signature), Vec::<String>::new());
}

#[test]
fn typed_calls_judge_how_they_bind_before_the_row() {
    let answer = |params: Value| json!({"returns_rows": false, "columns": [], "params": params, "diagnostics": [], "dialect": "postgres"});
    let bound = |answer: &Value, named: bool, sql: &str| {
        let mut answer = answer.clone();
        let call = json!({"call": {"named": named, "typed": true, "driver": "sqlx"}, "row": {"name": "sqlty.NoRows", "none": true}});
        let declared: Declared = serde_json::from_value(call).expect("declared");
        judge(&mut answer, &declared, false, sql);
        let messages: Vec<String> = answer["bound"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|found| found["message"].as_str().map(String::from))
            .collect();
        (
            messages,
            answer["unbound"] == true,
            answer["judged"].is_array(),
        )
    };
    let named = answer(json!([{"index": 1, "name": "id"}]));
    let numbered = answer(json!([{"index": 1}]));
    assert_eq!(
        bound(&numbered, true, "SELECT $1"),
        (vec!["sqlx's Named functions bind :name placeholders, but the query numbers its parameters".to_string()], true, false)
    );
    assert_eq!(
        bound(&named, true, "SELECT :id::int"),
        (vec!["sqlx reads :: as an escaped `:`, so the query's :: casts reach the database as `:`: use CAST(x AS type)".to_string()], false, true)
    );
    assert_eq!(
        bound(&named, true, "SELECT ':: ' || :id"),
        (Vec::new(), false, true)
    );
    assert_eq!(
        bound(&named, false, "SELECT :id"),
        (
            vec![
                "the query has :name placeholders, which only sqlx's Named functions bind"
                    .to_string()
            ],
            true,
            false
        )
    );
    assert_eq!(
        bound(&numbered, false, "SELECT $1"),
        (Vec::new(), false, true)
    );
    let unread = json!({"returns_rows": true, "columns": null, "params": [{"index": 1, "name": "id"}], "diagnostics": [], "dialect": "postgres"});
    assert_eq!(bound(&unread, true, "SELECT :id::int").0.len(), 1);
}

fn pgx_answer(declared: &Value, sql: &str, answered: &Value) -> (String, Value) {
    let declared: Declared = serde_json::from_value(declared.clone()).expect("declared");
    let mut sent = String::new();
    let answer = sqlty_wasm::declared::ask(&declared, sql, "postgres", None, |sql| {
        sent = sql.to_string();
        answered.clone()
    });
    (sent, answer)
}

#[test]
fn pgx_named_arguments_read_at_placeholders() {
    let pgx = json!({"call": {"bound": {"by": "pgx", "of": "pgx.NamedArgs"}}});
    let answered = json!({
        "params": [{"index": 1}, {"index": 2}],
        "diagnostics": [{"start": 7, "end": 9, "fix": [{"start": 21, "end": 23}]}, {"start": 23, "end": 23}, {"start": 2}, {"message": "whole query"}],
    });
    let sql = "SELECT @email, 'é' = @é, @name";
    let (sent, answer) = pgx_answer(&pgx, sql, &answered);
    assert_eq!(sent, "SELECT $1, 'é' = @é, $2");
    assert_eq!(
        answer["params"],
        json!([{"index": 1, "name": "email", "placeholder": "@email"}, {"index": 2, "name": "name", "placeholder": "@name"}])
    );
    assert_eq!(
        (
            &answer["diagnostics"][0]["start"],
            &answer["diagnostics"][0]["end"]
        ),
        (&json!(7), &json!(13))
    );
    assert_eq!(answer["diagnostics"][0]["fix"][0]["start"], json!(25));
    assert_eq!(answer["diagnostics"][1]["start"], json!(30));
    assert_eq!(answer["diagnostics"][2]["start"], json!(2));
    assert_eq!(answer["diagnostics"][3], json!({"message": "whole query"}));
    assert_eq!(answer["pgx"], json!({"numbered": false}));
    assert_eq!(
        pgx_answer(&pgx, "SELECT $1, @a", &answered).1["pgx"],
        json!({"numbered": true})
    );
    let typed = |params: usize| json!({"signature": {"name": "func", "params": vec![go("a", &["string"]); params]}});
    assert_eq!(pgx_answer(&typed(1), "SELECT @a", &answered).0, "SELECT $1");
    assert_eq!(
        pgx_answer(&typed(1), "SELECT @a + $1", &answered).0,
        "SELECT @a + $1"
    );
    assert_eq!(pgx_answer(&typed(0), "SELECT @a", &answered).0, "SELECT @a");
    assert_eq!(pgx_answer(&json!({}), "SELECT @a", &answered).1, answered);
    let failed = json!({"error": "no schema"});
    assert_eq!(
        pgx_answer(&pgx, "SELECT @a", &failed).1,
        json!({"error": "no schema", "pgx": {"numbered": false}})
    );
    let declared: Declared = serde_json::from_value(pgx).expect("declared");
    let sent = |dialect: &str| {
        let mut sent = String::new();
        sqlty_wasm::declared::ask(&declared, "SELECT @a", dialect, None, |sql| {
            sent = sql.to_string();
            answered.clone()
        });
        sent
    };
    assert_eq!(
        ["mysql", "mariadb", "cockroachdb"].map(sent),
        ["SELECT @a", "SELECT @a", "SELECT $1"]
    );
}

#[test]
fn pgx_names_are_judged() {
    let query = |params: Value, numbered: bool| json!({"returns_rows": false, "columns": [], "params": params, "diagnostics": [], "dialect": "postgres", "pgx": {"numbered": numbered}});
    let named = query(
        json!([{"index": 1, "name": "email"}, {"index": 2, "name": "id"}, {"index": 1, "name": "email"}]),
        false,
    );
    let call = |of: &str, strict: bool, names: Value, after: usize| json!({"call": {"bound": {"by": "pgx", "of": of, "strict": strict, "names": names, "after": after}}});
    let (found, answer) = judged(
        &named,
        &call("pgx.NamedArgs", false, json!(["emial", "id", "extra"]), 0),
    );
    assert_eq!(
        found,
        ["[param-count-mismatch] `@email` has no value in pgx.NamedArgs (pgx binds NULL)"]
    );
    assert_eq!(answer["binds"], json!([null, 2, null]));
    assert_eq!(
        messages(&named, &call("pgx.StrictNamedArgs", true, json!(["id", "extra"]), 2)),
        [
            "[param-count-mismatch] pgx drops the 2 arguments after pgx.StrictNamedArgs",
            "[param-count-mismatch] `@email` has no value in pgx.StrictNamedArgs: pgx fails",
            "[param-count-mismatch] `extra` of pgx.StrictNamedArgs is not a placeholder of the query: pgx fails",
        ]
    );
    assert_eq!(
        messages(&named, &call("pgx.NamedArgs", false, Value::Null, 0)),
        Vec::<String>::new()
    );
    assert_eq!(
        messages(&query(json!([{"index": 1, "name": "a"}]), true), &call("pgx.NamedArgs", false, json!(["a"]), 0)),
        ["[param-count-mismatch] pgx rewrites only the @name placeholders of a query given pgx.NamedArgs, so its numbered placeholders take the named values"]
    );
    assert_eq!(
        messages(&named, &json!({"call": {"args": 2}})),
        ["[param-count-mismatch] the query has @name placeholders, which only pgx's NamedArgs bind"]
    );
}

#[test]
fn sql_named_arguments_bind_as_the_driver_does() {
    let query = |dialect: &str, params: Value| json!({"returns_rows": false, "columns": [], "params": params, "diagnostics": [], "dialect": dialect});
    let call = |names: Value| json!({"call": {"bound": {"by": "sql-named", "names": names}}});
    let sqlite = query(
        "sqlite",
        json!([{"index": 1, "name": "id"}, {"index": 2, "name": "name"}]),
    );
    let (found, answer) = judged(&sqlite, &call(json!(["name", "x"])));
    assert_eq!(
        found,
        ["[param-count-mismatch] parameter `id` has no sql.Named argument"]
    );
    assert_eq!(answer["binds"], json!([2, null]));
    assert_eq!(
        messages(&query("sqlite", json!([{"index": 1}])), &call(json!(["id"]))),
        ["[param-count-mismatch] mattn/go-sqlite3 binds sql.Named arguments by name, so the query's `?` placeholders stay NULL"]
    );
    let postgres = query("postgres", json!([{"index": 1}]));
    let (found, answer) = judged(&postgres, &call(json!(["a", "b"])));
    assert_eq!(
        found,
        ["[param-count-mismatch] query takes 1 parameters, 2 given"]
    );
    assert_eq!(answer["binds"], json!([1, 2]));
    assert_eq!(
        messages(&query("mysql", json!([])), &call(json!(["a"]))),
        ["[param-count-mismatch] go-sql-driver/mysql rejects sql.Named arguments"]
    );
    assert_eq!(
        messages(&query("MySQL", json!([])), &call(json!(["a"]))),
        ["[param-count-mismatch] go-sql-driver/mysql rejects sql.Named arguments"]
    );
    assert_eq!(
        messages(
            &query("postgresql", json!([{"index": 1}])),
            &call(json!(["a", "b"]))
        ),
        ["[param-count-mismatch] query takes 1 parameters, 2 given"]
    );
    assert_eq!(
        messages(&query("duckdb", json!([])), &call(json!(["a"]))),
        Vec::<String>::new()
    );
    assert_eq!(
        messages(&query("mariadb", json!([])), &call(json!(["a"]))),
        ["[param-count-mismatch] go-sql-driver/mysql rejects sql.Named arguments"]
    );
    let cockroachdb = query("cockroachdb", json!([{"index": 1}]));
    assert_eq!(
        messages(&cockroachdb, &call(json!(["a", "b"]))),
        ["[param-count-mismatch] query takes 1 parameters, 2 given"]
    );
    assert_eq!(
        messages(&cockroachdb, &call(json!(["a"]))),
        Vec::<String>::new()
    );
}

#[test]
fn named_arguments_that_bind_every_placeholder_are_accepted() {
    let query = |dialect: &str, pgx: bool| {
        let mut answer = json!({"returns_rows": false, "columns": [], "params": [{"index": 1, "name": "email"}, {"index": 2, "name": "id"}], "diagnostics": [], "dialect": dialect});
        if pgx {
            answer["pgx"] = json!({"numbered": false});
        }
        answer
    };
    let pgx = json!({"call": {"bound": {"by": "pgx", "of": "pgx.StrictNamedArgs", "strict": true, "names": ["id", "email"]}}});
    let (found, answer) = judged(&query("postgres", true), &pgx);
    assert_eq!(found, Vec::<String>::new());
    assert_eq!(answer["binds"], json!([2, 1]));
    let sql_named = json!({"call": {"bound": {"by": "sql-named", "names": ["id", "email"]}}});
    assert_eq!(
        messages(&query("sqlite", false), &sql_named),
        Vec::<String>::new()
    );
    assert_eq!(
        messages(&query("postgres", true), &sql_named),
        ["[param-count-mismatch] the query has @name placeholders, which only pgx's NamedArgs bind"]
    );
    let typed = json!({"signature": {"name": "func", "params": [go("email", &["string"]), go("id", &["int64"])]}, "call": {}});
    assert_eq!(
        messages(&query("postgres", false), &typed),
        Vec::<String>::new()
    );
    assert_eq!(
        messages(&query("postgres", true), &typed),
        ["[param-count-mismatch] the query has @name placeholders, which only pgx's NamedArgs bind"]
    );
}
