//! Completion lists through the server.

#[expect(dead_code, reason = "this file uses part of the client")]
mod common;
mod pipe;

use common::Client;
use serde_json::{json, Value};

const SCHEMA: &str = "CREATE TABLE users (id INT NOT NULL, name TEXT);";

fn complete(client: &mut Client, line: u32, character: u32) -> Value {
    let position = json!({"line": line, "character": character});
    client.request(
        "textDocument/completion",
        json!({"textDocument": {"uri": "file:///work/q.py"}, "position": position}),
    )
}

#[test]
fn a_client_taking_list_defaults_gets_one_edit_range() {
    let completion = json!({"completionList": {"itemDefaults": ["editRange"]}});
    let capabilities = json!({"textDocument": {"completion": completion}});
    let mut client = Client::with(&capabilities, &json!({}), Some(SCHEMA));
    let text = "q = \"--sql\\nSELECT u. FROM users u\"\nk = \"--sql\\nSEL\"\n";
    client.open("file:///work/q.py", text);
    client.notification("textDocument/publishDiagnostics");

    let found = complete(&mut client, 0, 21);
    assert_eq!(
        found["itemDefaults"]["editRange"],
        json!({"start": {"line": 0, "character": 21}, "end": {"line": 0, "character": 21}})
    );
    let item = &found["items"][0];
    assert_eq!(item["label"], "id");
    assert!(item.get("textEdit").is_none());
    assert!(item.get("textEditText").is_none(), "the label");

    let skeleton = &complete(&mut client, 1, 15)["items"][0];
    assert_eq!(skeleton["textEditText"], "SELECT ${1} FROM ${2}");
    assert_eq!(skeleton["insertTextFormat"], 2);
    client.shutdown();
}

fn labels(found: &Value) -> Vec<&str> {
    let items = found["items"].as_array().map_or(&[][..], Vec::as_slice);
    items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect()
}

#[test]
fn a_typescript_template_completes_and_hovers_like_a_python_query() {
    let mut client = Client::with(&json!({}), &json!({}), Some(SCHEMA));
    let uri = "file:///work/q.ts";
    let text = "const rows = await sql<Row[]>`SELECT u. FROM users u WHERE id = ${id}`;\n";
    client.open_as(uri, "typescript", text);
    assert_eq!(
        client.notification("textDocument/publishDiagnostics")["diagnostics"],
        json!([])
    );

    let position = json!({"line": 0, "character": 39});
    let params = json!({"textDocument": {"uri": uri}, "position": position});
    let found = client.request("textDocument/completion", params);
    assert_eq!(labels(&found), ["id", "name"]);

    let position = json!({"line": 0, "character": 59});
    let params = json!({"textDocument": {"uri": uri}, "position": position});
    let hover = client.request("textDocument/hover", params);
    assert_eq!(
        hover["contents"]["value"],
        "Column `id` of `u`: `INT NOT NULL`"
    );
    client.shutdown();
}

#[test]
fn typescript_targets_name_the_tags_whose_templates_are_queries() {
    let options =
        json!({"typescript": {"targets": [{"tag": "db.query"}, {"tag": "/sql[A-Z]\\w*/"}]}});
    let mut client = Client::with(&json!({}), &options, Some(SCHEMA));
    let uri = "file:///work/q.tsx";
    let text = "db.query`SELECT u. FROM users u`;\nsqlRows`SELECT u. FROM users u`;\nsql`SELECT u. FROM users u`;\n";
    client.open_as(uri, "typescriptreact", text);
    client.notification("textDocument/publishDiagnostics");
    let complete = |client: &mut Client, line: u32, character: u32| {
        let position = json!({"line": line, "character": character});
        client.request(
            "textDocument/completion",
            json!({"textDocument": {"uri": uri}, "position": position}),
        )
    };
    assert_eq!(labels(&complete(&mut client, 0, 18)), ["id", "name"]);
    assert_eq!(labels(&complete(&mut client, 1, 17)), ["id", "name"]);
    assert_eq!(complete(&mut client, 2, 13), Value::Null);
    client.shutdown();
}
