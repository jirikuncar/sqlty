//! Completion lists through the server.

#[expect(dead_code, reason = "this file uses part of the client")]
mod common;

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
