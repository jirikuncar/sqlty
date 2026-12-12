//! Semantic tokens through the server.

mod common;

use common::{decoded, Client};
use serde_json::json;

#[test]
fn a_function_name_is_a_function_token() {
    let mut client = Client::start(&json!({}));
    let legend = &client.initialized["capabilities"]["semanticTokensProvider"]["legend"];
    assert_eq!(legend["tokenTypes"][6], "function");
    client.open("file:///work/q.py", "q = \"--sql\\nSELECT now()\"\n");
    assert_eq!(client.tokens("file:///work/q.py")[2], (0, 19, 3, 6, 0));
    client.shutdown();
}

const SCHEMA: &str = "CREATE TABLE users (id INT NOT NULL, name TEXT);";

#[test]
fn names_are_colored_by_what_the_checked_schema_says_they_are() {
    let mut client = Client::with(&json!({}), &json!({}), Some(SCHEMA));
    client.open(
        "file:///work/q.py",
        "q = \"--sql\\nSELECT u.name, now() FROM users AS u\"\n",
    );
    client.notification("textDocument/publishDiagnostics");
    let (class, variable, property, function) = (7, 10, 11, 6);
    let (declaration, default_library) = (1, 2);
    let kinds: Vec<_> = client
        .tokens("file:///work/q.py")
        .into_iter()
        .map(|(_, _, length, kind, modifiers)| (length, kind, modifiers))
        .collect();
    assert_eq!(
        kinds[2..],
        [
            (1, variable, 0),
            (4, property, 0),
            (3, function, default_library),
            (4, 0, 0),
            (5, class, 0),
            (2, 0, 0),
            (1, variable, declaration),
        ]
    );
    client.shutdown();
}

#[test]
fn a_check_that_loads_the_schema_asks_for_the_tokens_again() {
    let capabilities = json!({"workspace": {"semanticTokens": {"refreshSupport": true}}});
    let client = Client::with(&capabilities, &json!({}), Some(SCHEMA));
    client.open(
        "file:///work/q.py",
        "q = \"--sql\\nSELECT name FROM users\"\n",
    );
    client.asked("workspace/semanticTokens/refresh");
    client.shutdown();
}

#[test]
fn a_range_request_colors_the_queries_it_overlaps() {
    let mut client = Client::start(&json!({}));
    client.open(
        "file:///work/q.py",
        "a = \"--sql\\nSELECT 1\"\nb = \"--sql\\nSELECT 2\"\nc = \"--sql\\nSELECT 3\"\n",
    );
    let mut lines = |start: u32, end: u32| -> Vec<u64> {
        let range = json!({"start": {"line": start, "character": 10}, "end": {"line": end, "character": 0}});
        let tokens = client.request(
            "textDocument/semanticTokens/range",
            json!({"textDocument": {"uri": "file:///work/q.py"}, "range": range}),
        );
        decoded(&tokens).into_iter().map(|token| token.0).collect()
    };
    assert_eq!(lines(1, 2), [1, 1, 1]);
    assert_eq!(lines(0, 2), [0, 0, 0, 1, 1, 1]);
    client.shutdown();
}

#[test]
fn a_sql_file_is_colored_statement_by_statement() {
    let schema = "CREATE TABLE users (name TEXT); CREATE TABLE orders (id INT);";
    let mut client = Client::with(&json!({}), &json!({}), Some(schema));
    let text = "-- name: one\nSELECT name FROM users;\n-- name: two\nSELECT id FROM orders;\n";
    let document =
        json!({"uri": "file:///work/q.sql", "languageId": "sql", "version": 1, "text": text});
    client.notify("textDocument/didOpen", json!({"textDocument": document}));
    client.notification("textDocument/publishDiagnostics");
    let (keyword, comment, class, property) = (0, 3, 7, 11);
    let kinds: Vec<_> = client
        .tokens("file:///work/q.sql")
        .into_iter()
        .map(|(line, _, _, kind, _)| (line, kind))
        .collect();
    assert_eq!(
        kinds,
        [
            (0, comment),
            (1, keyword),
            (1, property),
            (1, keyword),
            (1, class),
            (2, comment),
            (3, keyword),
            (3, property),
            (3, keyword),
            (3, class),
        ]
    );
    let range = json!({"start": {"line": 3, "character": 0}, "end": {"line": 4, "character": 0}});
    let tokens = client.request(
        "textDocument/semanticTokens/range",
        json!({"textDocument": {"uri": "file:///work/q.sql"}, "range": range}),
    );
    let lines: Vec<_> = decoded(&tokens).into_iter().map(|token| token.0).collect();
    assert_eq!(
        lines,
        [2, 3, 3, 3, 3],
        "the second statement and its comment"
    );
    client.shutdown();
}

#[test]
fn a_sql_file_the_queries_do_not_name_is_not_colored() {
    let mut client = Client::start(&json!({}));
    let document = json!({"uri": "file:///work/unnamed.sql", "languageId": "sql", "version": 1,
                          "text": "SELECT 1;\n"});
    client.notify("textDocument/didOpen", json!({"textDocument": document}));
    client.notification("textDocument/publishDiagnostics");
    assert_eq!(client.tokens("file:///work/unnamed.sql"), []);
    client.shutdown();
}

#[test]
fn limited_highlighting_is_registered_for_those_languages() {
    let client = Client::with(
        &json!({}),
        &json!({"highlighting": {"languages": ["sql"]}}),
        None,
    );
    let tokens = &client.initialized["capabilities"]["semanticTokensProvider"];
    assert_eq!(
        tokens["documentSelector"],
        json!([{"language": "sql", "scheme": "file"}])
    );
    assert_eq!(
        (&tokens["full"], &tokens["range"]),
        (&json!(true), &json!(true))
    );
    client.shutdown();
}

#[test]
fn highlighting_can_be_limited_to_sql_files() {
    let mut client = Client::with(
        &json!({}),
        &json!({"highlighting": {"languages": ["sql"]}}),
        None,
    );
    client.open("file:///work/q.py", "q = \"--sql\\nSELECT 1\"\n");
    let tokens = client.request(
        "textDocument/semanticTokens/full",
        json!({"textDocument": {"uri": "file:///work/q.py"}}),
    );
    assert_eq!(tokens, serde_json::Value::Null);
    client.shutdown();
}

#[test]
fn sqlty_tokens_answer_whatever_the_languages_and_name_the_version() {
    let mut client = Client::with(
        &json!({}),
        &json!({"highlighting": {"languages": ["sql"]}}),
        Some(SCHEMA),
    );
    let uri = "file:///work/q.py";
    client.open(uri, "q = \"--sql\\nSELECT 1\"\n");
    client.notification("textDocument/publishDiagnostics");
    let answer = client.request("sqlty/tokens", json!({"textDocument": {"uri": uri}}));
    assert_eq!(answer["version"], 1);
    assert_eq!(decoded(&answer).len(), 3);
    client.shutdown();
}

#[test]
fn sqlty_tokens_answer_nothing_while_highlighting_is_off() {
    let mut client = Client::with(
        &json!({}),
        &json!({"highlighting": {"enable": false}}),
        None,
    );
    let uri = "file:///work/q.py";
    client.open(uri, "q = \"--sql\\nSELECT 1\"\n");
    let answer = client.request("sqlty/tokens", json!({"textDocument": {"uri": uri}}));
    assert_eq!(answer, serde_json::Value::Null);
    client.shutdown();
}

#[test]
fn a_typescript_template_is_colored_and_its_interpolations_are_not() {
    let mut client = Client::with(&json!({}), &json!({}), Some(SCHEMA));
    let uri = "file:///work/q.ts";
    client.open_as(
        uri,
        "typescript",
        "sql`SELECT name FROM users WHERE id = ${id}`;\n",
    );
    client.notification("textDocument/publishDiagnostics");
    let starts: Vec<_> = client
        .tokens(uri)
        .into_iter()
        .map(|(_, character, length, ..)| (character, length))
        .collect();
    assert_eq!(
        starts,
        [(4, 6), (11, 4), (16, 4), (21, 5), (27, 5), (33, 2), (36, 1)]
    );
    client.shutdown();
}

#[test]
fn a_typescript_file_is_not_colored_when_its_language_is_not_listed() {
    let options = json!({"completion": {"enable": false}, "definition": {"enable": false},
                         "highlighting": {"languages": ["python"]}});
    let mut client = Client::with(&json!({}), &options, Some(SCHEMA));
    let uri = "file:///work/q.ts";
    client.open_as(uri, "typescript", "sql`SELECT name FROM users`;\n");
    client.notification("textDocument/publishDiagnostics");
    let tokens = client.request(
        "textDocument/semanticTokens/full",
        json!({"textDocument": {"uri": uri}}),
    );
    assert_eq!(tokens, serde_json::Value::Null);
    client.shutdown();
}

#[test]
fn a_token_across_a_bare_carriage_return_is_cut_at_it() {
    let mut client = Client::start(&json!({}));
    client.open(
        "file:///work/q.py",
        "q = \"\"\"--sql\rSELECT 'abcdefgh\rx' AS n, /* long comment\ry */ 1\"\"\"\r",
    );
    let tokens = client.tokens("file:///work/q.py");
    assert!(tokens.iter().all(|token| token.2 < 64), "{tokens:?}");
    assert!(tokens.iter().any(|token| token.0 > 0), "{tokens:?}");
    client.shutdown();
}
