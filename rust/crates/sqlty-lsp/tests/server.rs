//! The language server over in-memory connections: protocol in, protocol out, with a fake
//! workspace.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails on any unexpected answer"
)]

use std::collections::BTreeSet;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread::JoinHandle;
use std::time::Duration;

mod pipe;

use lsp_server::{Connection, Message, Notification, Request, RequestId, Response};
use serde_json::{json, Value};

use sqlty_sql::analyzer::{load_schema_with_skipped, Schema};

use sqlty_lsp::{
    serve, CompletionContext, Diagnostic, Edit, Related, Settings, Severity, Workspace, EXIT_GRACE,
};

fn uri(path: &Path) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

static SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
    let mut sql = String::from(
        "CREATE TABLE users (id INT NOT NULL, name TEXT);\nCREATE TABLE orders (id INT, user_id INT REFERENCES users (id), state TEXT CHECK (state IN ('open')));\nCREATE VIEW active AS SELECT id FROM users;\nCREATE FUNCTION greeting(name TEXT) RETURNS TEXT AS 'SELECT name' LANGUAGE sql;\nCOMMENT ON COLUMN users.name IS 'Shown on the profile';\n",
    );
    for i in 0..540 {
        sql += &format!("CREATE TABLE t{i} (id INT);\n");
    }
    load_schema_with_skipped(&sql, "postgres").0
});

static RELEASE: AtomicBool = AtomicBool::new(false);
static HOLD: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);
static RESUME: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static CLOSING_RESUME: AtomicBool = AtomicBool::new(false);
static CLOSING_PAUSED: AtomicBool = AtomicBool::new(false);
static UNSTALL: AtomicBool = AtomicBool::new(false);
static LOADED: AtomicBool = AtomicBool::new(false);

fn line_of(text: &str, at: usize) -> usize {
    text.bytes().take(at).filter(|byte| *byte == b'\n').count() + 1
}

struct Fake {
    root: PathBuf,
    settings: Settings,
    generation: usize,
    checked: String,
    buffers: BTreeSet<PathBuf>,
}

impl Workspace for Fake {
    fn check(&mut self, _: &Path, text: &str) -> Result<Vec<Diagnostic>, String> {
        if text.contains("crash") {
            return Err("Traceback: crash".to_string());
        }
        if text.contains("others") {
            return Err(format!("read {:?}", self.buffers));
        }
        while text.contains("slow") && !RELEASE.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if text.contains("hold") {
            HELD.store(true, Ordering::SeqCst);
        }
        while text.contains("hold") && !HOLD.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if text.contains("pause") {
            PAUSED.store(true, Ordering::SeqCst);
        }
        while text.contains("pause") && !RESUME.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if text.contains("pause") {
            PAUSED.store(false, Ordering::SeqCst);
        }
        if text.contains("closing") {
            CLOSING_PAUSED.store(true, Ordering::SeqCst);
        }
        while text.contains("closing") && !CLOSING_RESUME.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if text.contains("closing") {
            CLOSING_PAUSED.store(false, Ordering::SeqCst);
        }
        while text.contains("stall") && !UNSTALL.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if text.contains("hang") {
            std::thread::sleep(3 * EXIT_GRACE);
        }
        let severity = if text.contains("warned") {
            Severity::Warning
        } else {
            Severity::Error
        };
        let named = [("unused", "unused-cte"), ("internal", "internal-error")];
        let rule = (named.iter())
            .find(|(word, _)| text.contains(word))
            .map_or("stale-type", |(_, rule)| rule);
        self.checked = text.to_string();
        let inside = text.match_indices("mid").map(|(at, _)| Diagnostic {
            rule: "stale-type".to_string(),
            message: "mid-character".to_string(),
            severity,
            start: at - 1,
            end: at + 3,
            line: line_of(text, at),
            fix: Vec::new(),
            source: None,
            related: Vec::new(),
        });
        Ok(text
            .match_indices("bad")
            .map(|(at, _)| Diagnostic {
                rule: rule.to_string(),
                message: "bad should be good".to_string(),
                severity,
                start: at,
                end: at + 3,
                line: line_of(text, at),
                fix: vec![
                    Edit {
                        start: 0,
                        end: 0,
                        replacement: "import good\n".to_string(),
                    },
                    Edit {
                        start: at,
                        end: at + 3,
                        replacement: "good".to_string(),
                    },
                ],
                source: None,
                related: text
                    .find("good")
                    .map(|at| Related {
                        start: at,
                        end: at + 4,
                        message: "good is here".to_string(),
                    })
                    .into_iter()
                    .collect(),
            })
            .chain(inside)
            .collect())
    }

    fn fix(&mut self, _: &Path, text: &str) -> Result<String, String> {
        if text.contains("nofix") {
            return Err("cannot fix".to_string());
        }
        Ok(text.replace("bad", "good"))
    }

    fn format(&mut self, _: &Path, text: &str) -> Result<String, String> {
        let text = text.replace("x=1", "x = 1");
        Ok(if text.ends_with('\n') {
            text
        } else {
            text + "\n"
        })
    }

    fn rewrite(&mut self, _: &Path, text: &str) -> Result<String, String> {
        Ok(text.replace("= \"--sql", "= SQL(\"--sql"))
    }

    fn strip(&mut self, _: &Path, text: &str) -> Result<String, String> {
        Ok(text.replace("SQL(\"--sql", "\"--sql"))
    }

    fn changed(&mut self) -> bool {
        self.buffers.clear();
        self.root.ends_with("kept")
    }

    fn buffer(&mut self, path: &Path, _: &str) {
        self.buffers.insert(path.to_path_buf());
    }

    fn closed(&mut self, path: &Path) -> bool {
        self.buffers.clear();
        path.ends_with("unsaved.py")
    }

    fn breaking(&mut self) -> Result<Vec<(PathBuf, Vec<Diagnostic>)>, String> {
        let Some(against) = &self.settings.against else {
            return Ok(Vec::new());
        };
        match against.as_str() {
            "broken" => return Err("no such ref".to_string()),
            "once" if self.generation > 1 => return Ok(Vec::new()),
            _ => {}
        }
        let finding = Diagnostic {
            rule: "unknown-column".to_string(),
            message: format!("bio is gone (in the code of {against})"),
            severity: Severity::Error,
            start: 4,
            end: 7,
            line: 1,
            fix: Vec::new(),
            source: Some("sqlty breaking (backward)".to_string()),
            related: Vec::new(),
        };
        Ok(vec![
            (self.root.join("gone.py"), vec![finding.clone()]),
            (self.root.join("old.py"), vec![finding]),
        ])
    }

    fn completion(&mut self, _: &Path) -> Option<CompletionContext> {
        let schema = if self.generation == 1 {
            SCHEMA.clone()
        } else {
            let sql = format!("CREATE TABLE gen{} (id INT);", self.generation);
            load_schema_with_skipped(&sql, "postgres").0
        };
        Some(CompletionContext {
            schema: Some(schema),
            dialect: "postgres".to_string(),
            import_style: self
                .checked
                .contains("bogus-style")
                .then(|| "bogus".to_string()),
            helper_starts: self
                .checked
                .match_indices("run(")
                .map(|(at, _)| at + 4)
                .collect(),
            schema_sql: None,
            schema_files: Vec::new(),
            query_format: None,
        })
    }
}

struct Client {
    connection: Connection,
    server: Option<JoinHandle<Result<(), String>>>,
    pending: Vec<Notification>,
    asked: Vec<String>,
    next: i32,
    opened: Arc<AtomicUsize>,
}

impl Client {
    fn start(capabilities: &Value) -> Self {
        let folders = json!([
            {"uri": "file:///work", "name": "work"},
            {"uri": "file:///broken", "name": "broken"},
        ]);
        Self::with(capabilities, &folders, &Value::Null)
    }

    fn with(capabilities: &Value, folders: &Value, options: &Value) -> Self {
        let opened = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&opened);
        let (connection, server) = pipe::connect(move |root: &Path, settings: &Settings| {
            count.fetch_add(1, Ordering::SeqCst);
            while root.ends_with("loading") && !LOADED.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if root.ends_with("broken") {
                Err("schema.sql does not exist".to_string())
            } else {
                Ok(Fake {
                    root: root.to_path_buf(),
                    settings: settings.clone(),
                    generation: count.load(Ordering::SeqCst),
                    checked: String::new(),
                    buffers: BTreeSet::new(),
                })
            }
        });
        let mut client = Self {
            connection,
            server: Some(server),
            pending: Vec::new(),
            asked: Vec::new(),
            next: 0,
            opened,
        };
        let result = client.request(
            "initialize",
            json!({"capabilities": capabilities, "workspaceFolders": folders, "initializationOptions": options}),
        );
        assert_eq!(result["serverInfo"]["name"], "sqlty");
        client.notify("initialized", json!({}));
        client
    }

    fn unloaded(connection: Connection, thread: JoinHandle<Result<(), String>>) -> Self {
        Self {
            connection,
            server: Some(thread),
            pending: Vec::new(),
            asked: Vec::new(),
            next: 0,
            opened: Arc::default(),
        }
    }

    fn notify(&self, method: &str, params: Value) {
        let notification = Notification::new(method.to_string(), params);
        self.connection.sender.send(notification.into()).unwrap();
    }

    fn open(&self, uri: &str, text: &str) {
        let document = json!({"uri": uri, "languageId": "python", "version": 1, "text": text});
        self.notify("textDocument/didOpen", json!({"textDocument": document}));
    }

    fn open_checked(&mut self, uri: &str, text: &str) -> Value {
        self.open(uri, text);
        self.notification("textDocument/publishDiagnostics")
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = RequestId::from(self.next);
        let request = Request::new(id.clone(), method.to_string(), params);
        self.connection.sender.send(request.into()).unwrap();
        loop {
            match self.receive() {
                Message::Response(response) if response.id == id => {
                    return response
                        .response_result
                        .unwrap_or_else(|error| json!({"error": error.code}));
                }
                Message::Notification(notification) => self.pending.push(notification),
                Message::Request(asked) => self.asked.push(asked.method),
                other @ Message::Response(_) => panic!("unexpected {other:?}"),
            }
        }
    }

    fn notification(&mut self, method: &str) -> Value {
        if let Some(at) = self.pending.iter().position(|n| n.method == method) {
            return self.pending.remove(at).params;
        }
        loop {
            match self.receive() {
                Message::Notification(n) if n.method == method => return n.params,
                Message::Notification(n) => self.pending.push(n),
                Message::Request(asked) => self.asked.push(asked.method),
                other @ Message::Response(_) => panic!("unexpected {other:?}"),
            }
        }
    }

    fn receive(&self) -> Message {
        self.connection
            .receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("the server answers")
    }

    fn shutdown(self) -> Vec<String> {
        self.finish().into_iter().map(|n| n.method).collect()
    }

    fn finish(mut self) -> Vec<Notification> {
        assert_eq!(self.request("shutdown", Value::Null), Value::Null);
        self.notify("exit", Value::Null);
        let server = self.server.take().unwrap();
        assert_eq!(server.join().unwrap(), Ok(()));
        let rest = self.connection.receiver.try_iter().filter_map(|m| match m {
            Message::Notification(n) => Some(n),
            _ => None,
        });
        self.pending.drain(..).chain(rest).collect()
    }
}

fn utf8() -> Value {
    json!({"general": {"positionEncodings": ["utf-8", "utf-16"]}})
}

fn edit(line: u32, from: u32, to: u32, text: &str) -> Value {
    json!({"range": {"start": {"line": line, "character": from}, "end": {"line": line, "character": to}}, "text": text})
}

fn bad_at(published: &Value) -> Vec<(u64, u64, u64)> {
    published
        .pointer("/diagnostics")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|d| {
            let at = |path: &str| d.pointer(path).and_then(Value::as_u64).unwrap();
            (
                at("/range/start/line"),
                at("/range/start/character"),
                at("/range/end/character"),
            )
        })
        .collect()
}

#[test]
fn changes_replace_their_ranges_in_order() {
    for (capabilities, inserted_at, found) in [
        (json!({}), 1, vec![(0, 1, 4), (1, 0, 3)]),
        (utf8(), 2, vec![(0, 2, 5), (1, 0, 3)]),
    ] {
        let mut client = Client::start(&capabilities);
        let uri = "file:///work/q.py";
        client.open_checked(uri, "éé\nzz\n");
        let changes = json!([
            edit(1, 0, 2, "bad"),
            edit(0, inserted_at, inserted_at, "bad")
        ]);
        client.notify(
            "textDocument/didChange",
            json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": changes}),
        );
        let published = client.notification("textDocument/publishDiagnostics");
        assert_eq!(published["version"], 2);
        assert_eq!(bad_at(&published), found, "{capabilities}");
        client.change(uri, 3, "x = bad\n");
        let published = client.notification("textDocument/publishDiagnostics");
        assert_eq!(bad_at(&published), vec![(0, 4, 7)]);
        client.shutdown();
    }
}

#[test]
fn a_character_past_its_line_end_edits_before_the_line_break() {
    for text in ["ab\nc\n", "ab\r\nc\r\n", "ab\rc\r"] {
        let mut client = Client::start(&json!({}));
        let uri = "file:///work/q.py";
        client.open_checked(uri, text);
        let changes = json!([edit(0, 9, 9, " bad"), edit(1, 0, 99, "bad")]);
        client.notify(
            "textDocument/didChange",
            json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": changes}),
        );
        let published = client.notification("textDocument/publishDiagnostics");
        assert_eq!(bad_at(&published), vec![(0, 3, 6), (1, 0, 3)], "{text:?}");
        client.shutdown();
    }
}

#[test]
fn a_change_past_the_end_appends_and_a_reversed_range_inserts() {
    let mut client = Client::start(&json!({}));
    let uri = "file:///work/q.py";
    client.open_checked(uri, "x\n");
    let changes = json!([edit(9, 0, 0, "bad"), edit(0, 1, 0, " bad")]);
    client.notify(
        "textDocument/didChange",
        json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": changes}),
    );
    let published = client.notification("textDocument/publishDiagnostics");
    assert_eq!(bad_at(&published), vec![(0, 2, 5), (1, 0, 3)]);
    client.shutdown();
}

#[test]
fn diagnostics_are_published_in_utf16_units() {
    let mut client = Client::start(&json!({}));
    let published = client.open_checked("file:///work/q.py", "é = bad\né = good\n");
    assert_eq!(published["version"], 1);
    let diagnostic = &published["diagnostics"][0];
    assert_eq!(
        diagnostic["relatedInformation"],
        json!([{
            "location": {
                "uri": "file:///work/q.py",
                "range": {"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 8}},
            },
            "message": "good is here",
        }])
    );
    assert_eq!(
        diagnostic["range"]["start"],
        json!({"line": 0, "character": 4})
    );
    assert_eq!(
        diagnostic["range"]["end"],
        json!({"line": 0, "character": 7})
    );
    assert_eq!(diagnostic["code"], "stale-type");
    assert_eq!(diagnostic["source"], "sqlty");
    assert_eq!(diagnostic["severity"], 1);
    assert_eq!(
        diagnostic["codeDescription"]["href"],
        "https://sqlty.kuncar.dev/reference/rules/stale-type/"
    );
    assert_eq!(diagnostic["tags"], Value::Null);
    let published = client.open_checked("file:///work/u.py", "unused = bad\n");
    assert_eq!(published["diagnostics"][0]["tags"], json!([1]));
    client.shutdown();
}

#[test]
fn utf8_positions_when_the_client_offers_them() {
    let mut client = Client::start(&utf8());
    let published = client.open_checked("file:///work/q.py", "é = bad\n");
    assert_eq!(
        published["diagnostics"][0]["range"]["start"]["character"],
        5
    );
    client.shutdown();
}

#[test]
fn a_quick_fix_carries_its_imports() {
    let mut client = Client::start(&json!({}));
    client.open_checked("file:///work/q.py", "x = 1\ny = bad\n");
    let range = json!({"start": {"line": 1, "character": 5}, "end": {"line": 1, "character": 5}});
    let actions = client.request(
        "textDocument/codeAction",
        json!({"textDocument": {"uri": "file:///work/q.py"}, "range": range, "context": {"diagnostics": []}}),
    );
    let action = &actions[0];
    assert_eq!(action["title"], "Fix stale-type");
    assert_eq!(action["kind"], "quickfix");
    let change = &action["edit"]["documentChanges"][0];
    assert_eq!(change["textDocument"]["version"], 1);
    let edits: Vec<_> = change["edits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["newText"])
        .collect();
    assert_eq!(edits, ["import good\n", "good"]);

    let elsewhere =
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}});
    let none = client.request(
        "textDocument/codeAction",
        json!({"textDocument": {"uri": "file:///work/q.py"}, "range": elsewhere, "context": {"diagnostics": []}}),
    );
    assert_eq!(none, json!([]));
    client.shutdown();
}

fn quick_fixes(client: &mut Client, uri: &str, line: usize, character: usize) -> Vec<Value> {
    let at = json!({"line": line, "character": character});
    let actions = client.request(
        "textDocument/codeAction",
        json!({"textDocument": {"uri": uri}, "range": {"start": at, "end": at}, "context": {"diagnostics": [], "only": ["quickfix"]}}),
    );
    actions.as_array().unwrap().clone()
}

fn titles(actions: &[Value]) -> Vec<&str> {
    actions
        .iter()
        .map(|action| action["title"].as_str().unwrap())
        .collect()
}

fn edits(action: &Value) -> &Value {
    action.pointer("/edit/documentChanges/0/edits").unwrap()
}

#[test]
fn a_quick_fix_ignores_the_rule_on_its_line() {
    let mut client = Client::start(&json!({}));
    client.open_checked("file:///work/q.py", "x = 1\ny = bad\n");
    let actions = quick_fixes(&mut client, "file:///work/q.py", 1, 5);
    assert_eq!(
        titles(&actions),
        ["Fix stale-type", "Ignore stale-type on this line"]
    );
    assert_ne!(actions[1]["isPreferred"], true);
    let end = json!({"line": 1, "character": 7});
    assert_eq!(
        edits(&actions[1]),
        &json!([{"range": {"start": end, "end": end}, "newText": "  # sqlty: ignore[stale-type]"}])
    );
    client.shutdown();
}

#[test]
fn no_quick_fix_ignores_an_internal_error() {
    let mut client = Client::start(&json!({}));
    client.open_checked("file:///work/q.py", "internal = bad\n");
    let actions = quick_fixes(&mut client, "file:///work/q.py", 0, 12);
    assert_eq!(titles(&actions), ["Fix internal-error"]);
    client.shutdown();
}

#[test]
fn a_line_offers_to_ignore_a_rule_once() {
    let mut client = Client::start(&json!({}));
    client.open_checked("file:///work/q.py", "y = badbad\n");
    let actions = quick_fixes(&mut client, "file:///work/q.py", 0, 7);
    assert_eq!(
        titles(&actions),
        [
            "Fix stale-type",
            "Ignore stale-type on this line",
            "Fix stale-type"
        ]
    );
    client.shutdown();
}

#[test]
fn an_ignore_joins_the_comment_that_is_there() {
    let mut client = Client::start(&json!({}));
    let uri = "file:///work/q.py";
    client.open_checked(uri, "y = bad  # sqlty: ignore[select-star]\n");
    let actions = quick_fixes(&mut client, uri, 0, 5);
    let range = json!({"start": {"line": 0, "character": 9}, "end": {"line": 0, "character": 37}});
    assert_eq!(
        edits(&actions[1]),
        &json!([{"range": range, "newText": "# sqlty: ignore[select-star, stale-type]"}])
    );
    client.shutdown();
}

#[test]
fn no_ignore_lands_inside_a_string() {
    let mut client = Client::start(&json!({}));
    let uri = "file:///work/q.py";
    client.open_checked(uri, "y = \"\"\"--sql\nbad\n\"\"\"\nz = bad + \\\n    1\n");
    for (line, character) in [(1, 1), (3, 5)] {
        let actions = quick_fixes(&mut client, uri, line, character);
        assert_eq!(titles(&actions), ["Fix stale-type"]);
    }
    client.shutdown();
}

#[test]
fn a_sql_file_ignores_with_a_sql_comment() {
    let mut client = Client::start(&json!({}));
    client.open_checked("file:///work/q.sql", "SELECT bad;\n");
    let actions = quick_fixes(&mut client, "file:///work/q.sql", 0, 8);
    let end = json!({"line": 0, "character": 11});
    assert_eq!(
        edits(actions.last().unwrap()),
        &json!([{"range": {"start": end, "end": end}, "newText": "  -- sqlty: ignore[stale-type]"}])
    );
    client.shutdown();
}

#[test]
fn a_sql_buffer_offers_fix_all_and_no_other_source_action() {
    let mut client = Client::start(&json!({}));
    let uri = "file:///work/q.sql";
    let document = json!({"uri": uri, "languageId": "sql", "version": 1, "text": "SELECT bad\n"});
    client.notify("textDocument/didOpen", json!({"textDocument": document}));
    let start = json!({"line": 0, "character": 0});
    let params = json!({"textDocument": {"uri": uri}, "range": {"start": start, "end": start}, "context": {"diagnostics": [], "only": ["source"]}});
    let actions = client.request("textDocument/codeAction", params);
    let kinds: Vec<&Value> = (actions.as_array().into_iter().flatten())
        .map(|action| &action["kind"])
        .collect();
    assert_eq!(kinds, ["source.fixAll.sqlty"]);
    client.shutdown();
}

#[test]
fn fix_all_edits_the_changed_span() {
    let mut client = Client::start(&json!({}));
    client.open("file:///work/q.py", "x = 1\ny = bad\n");
    let range = json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}});
    let only = |kinds: Value| json!({"textDocument": {"uri": "file:///work/q.py"}, "range": range, "context": {"diagnostics": [], "only": kinds}});
    let actions = client.request("textDocument/codeAction", only(json!(["source.fixAll"])));
    assert_eq!(actions[0]["kind"], "source.fixAll.sqlty");
    let edit = &actions[0]["edit"]["documentChanges"][0]["edits"][0];
    assert_eq!(edit["newText"], "goo", "`d` is common");
    assert_eq!(edit["range"]["start"], json!({"line": 1, "character": 4}));
    assert_eq!(edit["range"]["end"], json!({"line": 1, "character": 6}));
    let other = client.request("textDocument/codeAction", only(json!(["refactor"])));
    assert_eq!(other, json!([]));
    client.shutdown();
}

#[test]
fn format_is_a_source_action_beside_fix_all() {
    let mut client = Client::start(&json!({}));
    client.open("file:///work/q.py", "x=1\ny = bad\n");
    let range = json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}});
    let only = |kinds: Value| json!({"textDocument": {"uri": "file:///work/q.py"}, "range": range, "context": {"diagnostics": [], "only": kinds}});
    let actions = client.request("textDocument/codeAction", only(json!(["source.format"])));
    assert_eq!(actions[0]["kind"], "source.format.sqlty");
    assert_eq!(actions[0]["title"], "sqlty: format");
    let edit = &actions[0]["edit"]["documentChanges"][0]["edits"][0];
    assert_eq!(edit["newText"], " = ");
    let both = client.request("textDocument/codeAction", only(json!(["source"])));
    let kinds: Vec<_> = both
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["kind"].clone())
        .collect();
    assert_eq!(
        kinds,
        [json!("source.fixAll.sqlty"), json!("source.format.sqlty")]
    );
    client.open("file:///work/clean.py", "x = 1\n");
    let clean = json!({"textDocument": {"uri": "file:///work/clean.py"}, "range": range, "context": {"diagnostics": [], "only": ["source.format"]}});
    assert_eq!(client.request("textDocument/codeAction", clean), json!([]));
    client.shutdown();
}

#[test]
fn rewrite_and_strip_are_source_actions() {
    let mut client = Client::start(&json!({}));
    client.open("file:///work/q.py", "a = \"--sql\"\nb = SQL(\"--sql\")\n");
    let range = json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}});
    let only = |kinds: Value| json!({"textDocument": {"uri": "file:///work/q.py"}, "range": range, "context": {"diagnostics": [], "only": kinds}});
    let rewrite = client.request(
        "textDocument/codeAction",
        only(json!(["source.rewrite.sqlty"])),
    );
    assert_eq!(rewrite[0]["title"], "sqlty: rewrite");
    assert_eq!(
        rewrite[0]["edit"]["documentChanges"][0]["edits"][0]["newText"],
        "SQL("
    );
    let strip = client.request(
        "textDocument/codeAction",
        only(json!(["source.strip.sqlty"])),
    );
    assert_eq!(strip[0]["title"], "sqlty: strip");
    assert_eq!(strip.as_array().unwrap().len(), 1);
    client.shutdown();
}

#[test]
fn an_edit_is_checked_at_its_version() {
    let mut client = Client::start(&json!({}));
    client.open_checked("file:///work/q.py", "y = bad\n");
    let change = json!({"textDocument": {"uri": "file:///work/q.py", "version": 2}, "contentChanges": [{"text": "y = good\n"}]});
    client.notify("textDocument/didChange", change);
    let published = client.notification("textDocument/publishDiagnostics");
    assert_eq!(published["version"], 2);
    assert_eq!(published["diagnostics"], json!([]));
    client.notify(
        "textDocument/didClose",
        json!({"textDocument": {"uri": "file:///work/q.py"}}),
    );
    let closed = client.notification("textDocument/publishDiagnostics");
    assert_eq!(closed["diagnostics"], json!([]));
    client.shutdown();
}

#[test]
fn open_buffers_are_read_before_any_is_checked() {
    let mut client = Client::start(&json!({}));
    let read = "read {\"/kept/a.py\", \"/kept/unsaved.py\"}";
    client.open_checked("file:///kept/unsaved.py", "y = good\n");
    let first =
        json!({"uri": "file:///kept/a.py", "languageId": "python", "version": 1, "text": "others"});
    client.notify("textDocument/didOpen", json!({"textDocument": first}));
    client.notification("window/logMessage");
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [{"uri": "file:///kept/schema.sql", "type": 2}]}),
    );
    let logged = client.notification("window/logMessage");
    assert!(logged["message"].as_str().unwrap().ends_with(read));
    let close = json!({"textDocument": {"uri": "file:///kept/unsaved.py"}});
    client.notify("textDocument/didClose", close);
    let logged = client.notification("window/logMessage");
    let message = logged["message"].as_str().unwrap();
    assert!(message.ends_with("read {\"/kept/a.py\"}"), "{message}");
    client.shutdown();
}

#[test]
fn closing_an_unsaved_file_checks_the_other_buffers_again() {
    let mut client = Client::start(&json!({}));
    let (kept, unsaved) = ("file:///work/q.py", "file:///work/unsaved.py");
    client.open_checked(kept, "y = bad\n");
    let sql = json!({"uri": "file:///work/q.sql", "languageId": "sql", "version": 1, "text": ""});
    client.notify("textDocument/didOpen", json!({"textDocument": sql}));
    client.notification("textDocument/publishDiagnostics");
    client.notify("textDocument/didClose", json!({"textDocument": sql}));
    client.notification("textDocument/publishDiagnostics");
    client.open_checked(unsaved, "y = good\n");
    let close = json!({"textDocument": {"uri": unsaved}});
    client.notify("textDocument/didClose", close);
    let closed = client.notification("textDocument/publishDiagnostics");
    assert_eq!(
        (&closed["uri"], &closed["diagnostics"]),
        (&json!(unsaved), &json!([]))
    );
    let checked = client.notification("textDocument/publishDiagnostics");
    assert_eq!(
        (&checked["uri"], &checked["version"]),
        (&json!(kept), &json!(1))
    );
    client.shutdown();
}

#[test]
fn a_project_that_fails_to_load_is_reported_once() {
    let mut client = Client::start(&json!({}));
    client.open("file:///broken/a.py", "bad\n");
    let shown = client.notification("window/showMessage");
    assert_eq!(shown["message"], "sqlty: schema.sql does not exist");
    assert_eq!(shown["type"], 1);
    client.open("file:///broken/b.py", "bad\n");
    let published = client.open_checked("file:///work/q.py", "bad\n");
    assert_eq!(published["uri"], "file:///work/q.py");
    let rest = client.shutdown();
    assert!(
        !rest.iter().any(|method| method == "window/showMessage"),
        "{rest:?}"
    );
}

#[test]
fn a_running_check_does_not_hold_up_exit() {
    let client = Client::start(&json!({}));
    client.open("file:///work/q.py", "hang bad\n");
    let stopping = std::time::Instant::now();
    let rest = client.shutdown();
    assert!(stopping.elapsed() < 2 * EXIT_GRACE);
    assert!(
        !rest
            .iter()
            .any(|method| method == "textDocument/publishDiagnostics"),
        "{rest:?}"
    );
}

#[test]
fn a_failed_check_is_logged() {
    let mut client = Client::start(&json!({}));
    client.open("file:///work/q.py", "crash\n");
    let logged = client.notification("window/logMessage");
    assert_eq!(
        logged["message"],
        "sqlty: checking /work/q.py: Traceback: crash"
    );
    client.shutdown();
}

#[test]
fn saving_the_config_reloads_the_project_unless_it_reads_the_change() {
    for name in ["pyproject.toml", "sqlty.toml", "Cargo.toml"] {
        let mut client = Client::start(&json!({}));
        client.open_checked("file:///work/q.py", "bad\n");
        assert_eq!(client.opened.load(Ordering::SeqCst), 1);
        client.notify(
            "textDocument/didSave",
            json!({"textDocument": {"uri": format!("file:///work/{name}")}}),
        );
        client.notification("textDocument/publishDiagnostics");
        assert_eq!(client.opened.load(Ordering::SeqCst), 2, "{name}");
        client.shutdown();
    }
    let mut client = Client::start(&json!({}));
    client.open_checked("file:///kept/q.py", "bad\n");
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [{"uri": "file:///kept/schema.sql", "type": 2}]}),
    );
    let checked = client.notification("textDocument/publishDiagnostics");
    assert_eq!(checked["uri"], "file:///kept/q.py");
    assert_eq!(client.opened.load(Ordering::SeqCst), 1);
    client.open_checked("file:///work/q.py", "bad\n");
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [{"uri": "file:///work/schema.sql", "type": 2}]}),
    );
    client.notification("textDocument/publishDiagnostics");
    client.notification("textDocument/publishDiagnostics");
    assert_eq!(client.opened.load(Ordering::SeqCst), 3);
    client.shutdown();
}

#[test]
fn other_languages_and_requests_are_left_alone() {
    let mut client = Client::start(&json!({}));
    let document = json!({"uri": "file:///work/q.txt", "languageId": "plaintext", "version": 1, "text": "bad"});
    client.notify("textDocument/didOpen", json!({"textDocument": document}));
    let references = client.request(
        "textDocument/references",
        json!({"textDocument": {"uri": "file:///work/q.py"}, "position": {"line": 0, "character": 0}, "context": {"includeDeclaration": true}}),
    );
    assert_eq!(references, json!({"error": -32601}));
    let rest = client.shutdown();
    assert!(
        !rest
            .iter()
            .any(|method| method == "textDocument/publishDiagnostics"),
        "{rest:?}"
    );
}

#[test]
fn breaking_changes_in_files_that_are_not_open_are_published() {
    let root = std::env::temp_dir().join(format!("sqlty-lsp-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("old.py"), "q = bio\n").unwrap();
    let folder = uri(&root);
    let old = uri(&root.join("old.py"));
    let options = json!({"breaking": {"against": "main", "direction": "both"}});
    let mut client = Client::with(
        &json!({}),
        &json!([{"uri": folder, "name": "work"}]),
        &options,
    );
    let new = uri(&root.join("new.py"));
    let published = client.open_checked(new.as_str(), "ok\n");
    assert_eq!(published["uri"], old.as_str());
    let diagnostic = &published["diagnostics"][0];
    assert_eq!(diagnostic["source"], "sqlty breaking (backward)");
    assert_eq!(diagnostic["message"], "bio is gone (in the code of main)");
    assert_eq!(
        diagnostic["range"]["start"],
        json!({"line": 0, "character": 4})
    );

    client.open(old.as_str(), "q = bio\n");
    client.notify(
        "textDocument/didClose",
        json!({"textDocument": {"uri": old}}),
    );
    let closed = loop {
        let published = client.notification("textDocument/publishDiagnostics");
        if published["uri"] == old.as_str() && published["version"].is_null() {
            break published;
        }
    };
    assert_eq!(
        closed["diagnostics"][0]["source"],
        "sqlty breaking (backward)"
    );

    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [{"uri": uri(&root.join("schema.sql")), "type": 2}]}),
    );
    let reloaded = loop {
        let published = client.notification("textDocument/publishDiagnostics");
        if published["uri"] == old.as_str() {
            break published;
        }
    };
    assert_eq!(
        reloaded["diagnostics"][0]["source"],
        "sqlty breaking (backward)"
    );
    assert_eq!(client.opened.load(Ordering::SeqCst), 2);
    client.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn without_a_baseline_nothing_is_published_in_the_background() {
    let mut client = Client::start(&json!({}));
    let published = client.open_checked("file:///work/q.py", "ok\n");
    assert_eq!(published["uri"], "file:///work/q.py");
    let rest = client.shutdown();
    assert!(
        !rest
            .iter()
            .any(|method| method == "textDocument/publishDiagnostics"),
        "{rest:?}"
    );
}

fn labels(found: &Value) -> Value {
    if found.is_null() {
        return Value::Null;
    }
    json!(found["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["label"].clone())
        .collect::<Vec<_>>())
}

impl Client {
    fn complete(&mut self, uri: &str, line: u32, character: u32) -> Value {
        let position = json!({"line": line, "character": character});
        self.request(
            "textDocument/completion",
            json!({"textDocument": {"uri": uri}, "position": position, "context": {"triggerKind": 2, "triggerCharacter": "."}}),
        )
    }

    fn change(&self, uri: &str, version: i32, text: &str) {
        let change = json!({"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]});
        self.notify("textDocument/didChange", change);
    }
}

#[test]
fn completion_hover_and_highlighting_are_advertised_unless_off() {
    for (options, advertised, hover, highlighting) in [
        (Value::Null, true, true, true),
        (json!({"completion": {"enable": true}}), true, true, true),
        (json!({"completion": {"enable": false}}), false, true, true),
        (json!({"hover": {"enable": false}}), true, false, true),
        (
            json!({"signatureHelp": {"enable": false}}),
            true,
            true,
            true,
        ),
        (
            json!({"highlighting": {"enable": false}}),
            true,
            true,
            false,
        ),
    ] {
        let signatures = options.pointer("/signatureHelp/enable") != Some(&json!(false));
        let (connection, thread) =
            pipe::connect(|_: &Path, _: &Settings| -> Result<Fake, String> { Err(String::new()) });
        let mut client = Client::unloaded(connection, thread);
        let result = client.request(
            "initialize",
            json!({"capabilities": {}, "initializationOptions": options}),
        );
        assert_eq!(result["capabilities"]["textDocumentSync"]["change"], 2);
        let tokens = &result["capabilities"]["semanticTokensProvider"];
        if highlighting {
            assert_eq!(tokens["full"], true);
            assert_eq!(
                tokens["legend"]["tokenTypes"],
                json!([
                    "keyword",
                    "string",
                    "number",
                    "comment",
                    "operator",
                    "parameter",
                    "function",
                    "class",
                    "interface",
                    "namespace",
                    "variable",
                    "property",
                    "type",
                    "enumMember"
                ])
            );
            assert_eq!(
                tokens["legend"]["tokenModifiers"],
                json!(["declaration", "defaultLibrary", "deprecated"])
            );
        } else {
            assert!(tokens.is_null(), "{tokens}");
        }
        assert_eq!(
            result["capabilities"]["hoverProvider"],
            if hover { json!(true) } else { Value::Null }
        );
        let signature = &result["capabilities"]["signatureHelpProvider"];
        if signatures {
            assert_eq!(signature["triggerCharacters"], json!(["(", ","]));
            assert_eq!(signature["retriggerCharacters"], json!([","]));
        } else {
            assert!(signature.is_null(), "{signature}");
        }
        let provider = &result["capabilities"]["completionProvider"];
        if advertised {
            assert_eq!(provider["triggerCharacters"], json!(["."]));
            assert_eq!(provider["resolveProvider"], true);
        } else {
            assert!(provider.is_null(), "{provider}");
        }
        client.notify("initialized", json!({}));
        client.shutdown();
    }
}

#[test]
fn a_request_before_initialized_is_answered() {
    let (connection, thread) =
        pipe::connect(|_: &Path, _: &Settings| -> Result<Fake, String> { Err(String::new()) });
    let mut client = Client::unloaded(connection, thread);
    client.request("initialize", json!({"capabilities": {}}));
    let answer = client.request(
        "textDocument/documentLink",
        json!({"textDocument": {"uri": "file:///work/q.py"}}),
    );
    assert_eq!(answer, json!({"error": -32601}), "method not found");
    client.notify("initialized", json!({}));
    client.shutdown();
}

#[test]
fn completion_after_a_dot_lists_the_columns() {
    let mut client = Client::start(&json!({}));
    let text = "q = \"--sql\\nSELECT u. FROM users u\"\n";
    client.open_checked("file:///work/q.py", text);
    let found = client.complete("file:///work/q.py", 0, 21);
    assert_eq!(labels(&found), json!(["id", "name"]));
    assert_eq!(found["isIncomplete"], false);
    let item = &found["items"][0];
    assert_eq!(item["kind"], 5, "a field");
    assert_eq!(item["sortText"], "0000");
    assert_eq!(item["labelDetails"], json!({"description": "u"}));
    assert_eq!(
        item["textEdit"]["range"],
        json!({"start": {"line": 0, "character": 21}, "end": {"line": 0, "character": 21}})
    );
    assert!(item.get("detail").is_none(), "left to resolve");

    let resolved = client.request("completionItem/resolve", item.clone());
    assert_eq!(resolved["detail"], "INT NOT NULL");
    assert_eq!(
        resolved["documentation"]["value"],
        "Column of `u`: `INT NOT NULL`"
    );
    let resolved = client.request("completionItem/resolve", found["items"][1].clone());
    assert_eq!(
        resolved["documentation"]["value"],
        "Column of `u`: `TEXT NULL`\n\nShown on the profile"
    );

    let text = "q = \"--sql\\nSEL\"\nk = \"--sql\\nSELECT id FROM users UNION A\"\no = \"--sql\\nSELECT id AS n FROM users ORDER BY \"\ns = \"--sql\\nSELECT id FROM orders WHERE state = '\"\n";
    client.change("file:///work/q.py", 2, text);
    let skeleton = &client.complete("file:///work/q.py", 0, 15)["items"][0];
    assert_eq!(skeleton["kind"], 15, "a snippet");
    assert_eq!(skeleton["insertTextFormat"], 2);
    assert_eq!(skeleton["textEdit"]["newText"], "SELECT ${1} FROM ${2}");
    let keyword = &client.complete("file:///work/q.py", 1, 40)["items"][0];
    assert_eq!(
        (&keyword["label"], &keyword["kind"]),
        (&json!("ALL"), &json!(14))
    );
    assert!(keyword.get("insertTextFormat").is_none());
    let result = &client.complete("file:///work/q.py", 2, 47)["items"][0];
    assert_eq!(
        (&result["label"], &result["kind"]),
        (&json!("n"), &json!(5))
    );
    let value = &client.complete("file:///work/q.py", 3, 49)["items"][0];
    assert_eq!(
        (&value["label"], &value["kind"]),
        (&json!("open"), &json!(20))
    );
    client.shutdown();
}

#[test]
fn completion_in_helper_strings_only() {
    let mut client = Client::start(&json!({}));
    let text = "run(\"SELECT * FROM us\")\nother(\"SELECT * FROM us\")\n";
    client.open_checked("file:///work/q.py", text);
    assert_eq!(
        labels(&client.complete("file:///work/q.py", 0, 21)),
        json!(["users"])
    );
    assert_eq!(client.complete("file:///work/q.py", 1, 23), Value::Null);
    assert_eq!(client.complete("file:///work/q.py", 0, 1), Value::Null);
    assert_eq!(client.complete("file:///nowhere/q.py", 0, 1), Value::Null);

    let edited = format!("# a comment\n{text}");
    client.change("file:///work/q.py", 2, &edited);
    assert_eq!(
        labels(&client.complete("file:///work/q.py", 1, 21)),
        json!(["users"]),
        "the helper string moved with the edit, before the edit was checked"
    );
    client.shutdown();
}

#[test]
fn a_long_list_is_capped_and_incomplete() {
    let mut client = Client::start(&json!({}));
    let text = "q = \"--sql\\nSELECT * FROM t\"\n";
    client.open_checked("file:///work/q.py", text);
    let found = client.complete("file:///work/q.py", 0, 27);
    assert_eq!(found["items"].as_array().unwrap().len(), 200);
    assert_eq!(found["isIncomplete"], true);
    client.change(
        "file:///work/q.py",
        2,
        "q = \"--sql\\nSELECT * FROM t53\"\n",
    );
    let found = client.complete("file:///work/q.py", 0, 29);
    assert_eq!(found["items"].as_array().unwrap().len(), 11);
    assert_eq!(found["isIncomplete"], false);
    client.shutdown();
}

#[test]
fn completion_is_answered_while_a_check_runs() {
    let mut client = Client::start(&json!({}));
    let text = "q = \"--sql\\nSELECT u. FROM users u\"\n";
    client.open_checked("file:///work/q.py", text);
    client.change("file:///work/q.py", 2, &format!("{text}slow = 1\n"));
    std::thread::sleep(Duration::from_millis(50));
    client.notify("$/cancelRequest", json!({"id": 999}));
    assert_eq!(
        labels(&client.complete("file:///work/q.py", 0, 21)),
        json!(["id", "name"])
    );
    RELEASE.store(true, Ordering::SeqCst);
    let published = client.notification("textDocument/publishDiagnostics");
    assert_eq!(published["version"], 2);
    client.shutdown();
}

#[test]
fn requests_before_the_project_loads_are_answered_once_it_does() {
    let folders = json!([{"uri": "file:///loading", "name": "loading"}]);
    let client = Client::with(&json!({}), &folders, &Value::Null);
    let uri = "file:///loading/q.py";
    client.open(uri, "q = \"--sql\\nSELECT u. FROM users u\"\n");
    client.open("file:///loading/closed.py", "x = 1\n");
    let closed = json!({"uri": "file:///loading/closed.py"});
    for (id, method, character) in [
        (900, "textDocument/hover", 0),
        (901, "textDocument/completion", 21),
        (902, "textDocument/hover", 28),
    ] {
        let position = json!({"line": 0, "character": character});
        let document = if id == 900 {
            closed.clone()
        } else {
            json!({"uri": uri})
        };
        let params = json!({"textDocument": document, "position": position});
        let request = Request::new(RequestId::from(id), method.to_string(), params);
        client.connection.sender.send(request.into()).unwrap();
    }
    client.notify("textDocument/didClose", json!({"textDocument": closed}));
    let mut answers = Vec::new();
    while answers.len() < 3 {
        if let Message::Response(response) = client.receive() {
            answers.push((response.id, response.response_result.unwrap()));
            LOADED.store(true, Ordering::SeqCst);
        }
    }
    assert_eq!(answers[0], (RequestId::from(900), Value::Null));
    assert_eq!(answers[1].0, RequestId::from(901));
    assert_eq!(labels(&answers[1].1), json!(["id", "name"]));
    assert_eq!(answers[2].0, RequestId::from(902));
    assert_eq!(
        answers[2].1["contents"]["value"],
        "Table `public.users`\n- `id` `INT NOT NULL`\n- `name` `TEXT NULL`"
    );
    client.shutdown();
}

#[test]
fn a_reload_swaps_the_schema_completion_reads() {
    let mut client = Client::start(&json!({}));
    let text = "q = \"--sql\\nSELECT * FROM gen\"\n";
    client.open_checked("file:///work/q.py", text);
    assert_eq!(
        labels(&client.complete("file:///work/q.py", 0, 29)),
        json!(["generate_series", "generate_subscripts"])
    );
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [{"uri": "file:///work/schema.sql", "type": 2}]}),
    );
    client.notification("textDocument/publishDiagnostics");
    assert_eq!(
        labels(&client.complete("file:///work/q.py", 0, 29)),
        json!(["gen2", "generate_series", "generate_subscripts"])
    );
    client.shutdown();
}

#[test]
fn completion_can_be_turned_off() {
    let mut client = Client::with(
        &json!({}),
        &json!([{"uri": "file:///work", "name": "work"}]),
        &json!({"completion": {"enable": false}}),
    );
    let text = "q = \"--sql\\nSELECT u. FROM users u\"\n";
    client.open_checked("file:///work/q.py", text);
    assert_eq!(client.complete("file:///work/q.py", 0, 21), Value::Null);
    client.shutdown();
}

impl Client {
    fn hover(&mut self, uri: &str, line: u32, character: u32) -> Value {
        let position = json!({"line": line, "character": character});
        self.request(
            "textDocument/hover",
            json!({"textDocument": {"uri": uri}, "position": position}),
        )
    }
}

#[test]
fn hover_says_what_a_word_of_a_query_is() {
    let mut client = Client::start(&json!({}));
    let text =
        "q = \"--sql\\nSELECT 1 FROM users u WHERE u.id = 1\"\nrun(\"SELECT 1 FROM users\")\n";
    client.open_checked("file:///work/q.py", text);
    let found = client.hover("file:///work/q.py", 0, 43);
    assert_eq!(
        found["contents"],
        json!({"kind": "markdown", "value": "Column `id` of `u`: `INT NOT NULL`"})
    );
    assert_eq!(
        found["range"],
        json!({"start": {"line": 0, "character": 42}, "end": {"line": 0, "character": 44}})
    );
    let table = client.hover("file:///work/q.py", 1, 21);
    assert!(
        table["contents"]["value"]
            .as_str()
            .unwrap()
            .starts_with("Table `public.users`\n- `id` `INT NOT NULL`"),
        "{table}"
    );
    assert_eq!(client.hover("file:///work/q.py", 0, 1), Value::Null);
    assert_eq!(client.hover("file:///nowhere/q.py", 0, 1), Value::Null);
    client.shutdown();
}

impl Client {
    fn signature_help(&mut self, uri: &str, line: u32, character: u32) -> Value {
        let position = json!({"line": line, "character": character});
        self.request(
            "textDocument/signatureHelp",
            json!({"textDocument": {"uri": uri}, "position": position}),
        )
    }
}

#[test]
fn signature_help_names_the_active_parameter_of_a_call() {
    let mut client = Client::start(&json!({}));
    let text = "q = \"--sql\\nSELECT left(name, 3), upper(name), left(name, 3, 4) FROM users\"\n";
    client.open_checked("file:///work/q.py", text);
    let found = client.signature_help("file:///work/q.py", 0, 30);
    assert_eq!(
        found,
        json!({
            "signatures": [{
                "label": "left(string: text, n: integer) -> text",
                "documentation": {
                    "kind": "markdown",
                    "value": "[Documentation](https://www.postgresql.org/docs/19/functions-string.html#FUNCTIONS-STRING-OTHER)",
                },
                "parameters": [{"label": [5, 17]}, {"label": [19, 29]}],
            }],
            "activeSignature": 0,
            "activeParameter": 1,
        })
    );
    let upper = client.signature_help("file:///work/q.py", 0, 40);
    assert_eq!(upper["signatures"][0]["label"], "upper(text) -> text");
    assert_eq!(upper["activeParameter"], 0);
    let past = client.signature_help("file:///work/q.py", 0, 61);
    assert_eq!(past["activeParameter"], 2);
    assert_eq!(
        client.signature_help("file:///work/q.py", 0, 20),
        Value::Null
    );
    assert_eq!(
        client.signature_help("file:///nowhere/q.py", 0, 1),
        Value::Null
    );
    client.shutdown();
}

#[test]
fn signature_help_can_be_turned_off() {
    let mut client = Client::with(
        &json!({}),
        &json!([{"uri": "file:///work", "name": "work"}]),
        &json!({"signatureHelp": {"enable": false}}),
    );
    client.open_checked(
        "file:///work/q.py",
        "q = \"--sql\\nSELECT upper(name) FROM users\"\n",
    );
    assert_eq!(
        client.signature_help("file:///work/q.py", 0, 26),
        Value::Null
    );
    client.shutdown();
}

#[test]
fn hover_can_be_turned_off() {
    let mut client = Client::with(
        &json!({}),
        &json!([{"uri": "file:///work", "name": "work"}]),
        &json!({"hover": {"enable": false}}),
    );
    client.open_checked("file:///work/q.py", "q = \"--sql\\nSELECT 1 FROM users\"\n");
    assert_eq!(client.hover("file:///work/q.py", 0, 26), Value::Null);
    client.shutdown();
}

impl Client {
    fn asked(&mut self, method: &str) {
        while !self.asked.iter().any(|asked| asked == method) {
            match self.receive() {
                Message::Request(asked) => self.asked.push(asked.method),
                Message::Notification(n) => self.pending.push(n),
                other @ Message::Response(_) => panic!("unexpected {other:?}"),
            }
        }
    }

    fn tokens(&mut self, uri: &str) -> Value {
        self.request(
            "textDocument/semanticTokens/full",
            json!({"textDocument": {"uri": uri}}),
        )
    }
}

fn decoded(tokens: &Value) -> Vec<(u64, u64, u64, u64)> {
    let data: Vec<u64> = serde_json::from_value(tokens["data"].clone()).unwrap();
    let (mut line, mut character) = (0, 0);
    data.chunks(5)
        .map(|token| {
            line += token[0];
            character = if token[0] == 0 {
                character + token[1]
            } else {
                token[1]
            };
            (line, character, token[2], token[3])
        })
        .collect()
}

#[test]
fn semantic_tokens_color_the_sql_of_checked_strings() {
    let mut client = Client::start(&json!({}));
    let text =
        "é = \"--sql\\nSELECT 'é' FROM t\"\nq = \"\"\"--sql\nSELECT 1\"\"\"\nx = \"SELECT 2\"\n";
    client.open("file:///work/q.py", text);
    let (keyword, string, number, comment) = (0, 1, 2, 3);
    assert_eq!(
        decoded(&client.tokens("file:///work/q.py")),
        [
            (0, 5, 5, comment),
            (0, 12, 6, keyword),
            (0, 19, 3, string),
            (0, 23, 4, keyword),
            (1, 7, 5, comment),
            (2, 0, 6, keyword),
            (2, 7, 1, number),
        ],
        "in UTF-16 units"
    );
    assert_eq!(client.tokens("file:///nowhere/q.py"), Value::Null);
    client.notification("textDocument/publishDiagnostics");
    assert!(client.asked.is_empty(), "the check found nothing new");
    client.shutdown();
}

#[test]
fn a_check_that_finds_helper_strings_asks_for_the_tokens_again() {
    let capabilities = json!({"workspace": {"semanticTokens": {"refreshSupport": true}}});
    let mut client = Client::start(&capabilities);
    client.open_checked("file:///work/q.py", "run(\"SELECT 1\")\n");
    client.asked("workspace/semanticTokens/refresh");
    assert_eq!(decoded(&client.tokens("file:///work/q.py")).len(), 2);
    assert_eq!(client.asked, ["workspace/semanticTokens/refresh"]);
    client.shutdown();
}

#[test]
fn highlighting_can_be_turned_off() {
    let mut client = Client::with(
        &json!({}),
        &json!([{"uri": "file:///work", "name": "work"}]),
        &json!({"highlighting": {"enable": false}}),
    );
    client.open("file:///work/q.py", "q = \"--sql\\nSELECT 1\"\n");
    assert_eq!(client.tokens("file:///work/q.py"), Value::Null);
    client.shutdown();
}

#[test]
fn malformed_and_unknown_messages_change_nothing() {
    let mut client = Client::start(&json!({}));
    let doc = |uri: &str| json!({"uri": uri, "version": 2});
    for (method, params) in [
        ("textDocument/didOpen", json!({})),
        ("textDocument/didChange", json!({})),
        (
            "textDocument/didChange",
            json!({"textDocument": doc("file:///work/q.py"), "contentChanges": []}),
        ),
        (
            "textDocument/didChange",
            json!({"textDocument": doc("file:///work/q.py"), "contentChanges": [{"text": "bad"}]}),
        ),
        ("textDocument/didClose", json!({})),
        (
            "textDocument/didClose",
            json!({"textDocument": {"uri": "file:///work/q.py"}}),
        ),
        ("textDocument/didSave", json!({})),
        (
            "textDocument/didSave",
            json!({"textDocument": {"uri": "file:///work/q.py"}}),
        ),
        ("workspace/didChangeWatchedFiles", json!({})),
        (
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": "file:///work/q.py", "type": 2}]}),
        ),
    ] {
        client.notify(method, params);
    }
    let answered = Response::new_ok(RequestId::from(99), Value::Null);
    client.connection.sender.send(answered.into()).unwrap();
    for method in [
        "textDocument/completion",
        "textDocument/hover",
        "textDocument/signatureHelp",
        "textDocument/definition",
        "textDocument/semanticTokens/full",
        "textDocument/semanticTokens/range",
        "completionItem/resolve",
        "textDocument/codeAction",
    ] {
        assert_eq!(
            client.request(method, json!({})),
            json!({"error": -32602}),
            "{method}"
        );
    }
    let published = client.open_checked("file:///work/q.py", "bad\n");
    assert_eq!(published["diagnostics"].as_array().unwrap().len(), 1);
    client.shutdown();
}

struct Plain;

impl Workspace for Plain {
    fn check(&mut self, _: &Path, _: &str) -> Result<Vec<Diagnostic>, String> {
        Ok(Vec::new())
    }
    fn fix(&mut self, _: &Path, text: &str) -> Result<String, String> {
        Ok(text.to_string())
    }
    fn format(&mut self, _: &Path, text: &str) -> Result<String, String> {
        Ok(text.to_string())
    }
    fn rewrite(&mut self, _: &Path, text: &str) -> Result<String, String> {
        Ok(text.to_string())
    }
    fn strip(&mut self, _: &Path, text: &str) -> Result<String, String> {
        Ok(text.to_string())
    }
    fn changed(&mut self) -> bool {
        false
    }
}

#[test]
fn a_workspace_has_no_breaking_changes_or_completion_unless_it_says() {
    assert_eq!(Plain.breaking(), Ok(Vec::new()));
    assert!(Plain.completion(Path::new("q.py")).is_none());
    assert!(!Plain.closed(Path::new("q.py")));
}

impl Client {
    fn actions(&mut self, uri: &str, only: &Value) -> Value {
        let range =
            json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}});
        self.request(
            "textDocument/codeAction",
            json!({"textDocument": {"uri": uri}, "range": range, "context": {"diagnostics": [], "only": only}}),
        )
    }

    fn logged(&mut self) -> String {
        self.notification("window/logMessage")["message"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

#[test]
fn no_code_actions_without_current_diagnostics_or_a_fix() {
    let mut client = Client::start(&json!({}));
    let fix_all = json!(["source.fixAll"]);
    assert_eq!(client.actions("file:///work/none.py", &fix_all), json!([]));
    assert_eq!(
        client.actions("file:///work/none.py", &json!(null)),
        json!([])
    );
    client.open("file:///work/c.py", "crash\n");
    assert!(client.logged().contains("crash"));
    assert_eq!(client.actions("file:///work/c.py", &json!(null)), json!([]));
    client.open_checked("file:///work/v.py", "bad\n");
    client.change("file:///work/v.py", 2, "crash\n");
    assert!(client.logged().contains("crash"));
    assert_eq!(client.actions("file:///work/v.py", &json!(null)), json!([]));
    client.open_checked("file:///work/f.py", "bad nofix\n");
    client.open_checked("file:///work/m.py", "amid\n");
    let unfixable = client.actions("file:///work/m.py", &json!(null));
    assert_eq!(
        titles(unfixable.as_array().unwrap()),
        ["Ignore stale-type on this line"]
    );
    assert_eq!(client.actions("file:///work/f.py", &fix_all), json!([]));
    assert!(client.logged().ends_with("f.py: cannot fix"));
    client.shutdown();
}

#[test]
fn a_file_outside_the_folders_is_checked_in_its_own_and_one_without_a_path_not_at_all() {
    let mut client = Client::start(&json!({}));
    client.open("untitled:Untitled-1", "bad\n");
    let published = client.open_checked("file:///elsewhere/q.py", "bad\n");
    assert_eq!(published["uri"], "file:///elsewhere/q.py");
    assert_eq!(client.hover("file:///elsewhere/q.py", 0, 99), Value::Null);
    client.shutdown();
}

#[test]
fn highlighting_skips_blank_lines_and_marks_parameters() {
    let mut client = Client::start(&json!({}));
    client.open_checked(
        "file:///work/q.py",
        "q = \"\"\"--sql\n/* a\n\n b */ SELECT 1 + %s\n\"\"\"\n",
    );
    let types: Vec<u64> = decoded(&client.tokens("file:///work/q.py"))
        .into_iter()
        .map(|token| token.3)
        .collect();
    assert!(
        types.contains(&3) && types.contains(&4) && types.contains(&5),
        "{types:?}"
    );
    client.open_checked(
        "file:///work/s.py",
        "# bogus-style\nq = \"--sql\\nSELECT 1\"\n",
    );
    assert_eq!(client.tokens("file:///work/s.py"), json!({"data": []}));
    client.shutdown();
}

#[test]
fn a_baseline_that_fails_is_logged() {
    let mut client = Client::with(
        &json!({}),
        &json!([{"uri": "file:///work", "name": "work"}]),
        &json!({"breaking": {"against": "broken"}}),
    );
    client.open("file:///work/q.py", "ok\n");
    assert_eq!(client.logged(), "sqlty: checking the baseline: no such ref");
    client.shutdown();
}

#[test]
fn breaking_changes_gone_after_a_reload_are_cleared_unless_open() {
    let root = std::env::temp_dir().join(format!("sqlty-lsp-once-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("old.py"), "q = bio\n").unwrap();
    let folder = uri(&root);
    let old = uri(&root.join("old.py"));
    let mut client = Client::with(
        &json!({}),
        &json!([{"uri": folder, "name": "work"}]),
        &json!({"breaking": {"against": "once"}}),
    );
    let new = uri(&root.join("new.py"));
    let published = client.open_checked(new.as_str(), "ok\n");
    assert_eq!(published["uri"], old.as_str());
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes": [{"uri": uri(&root.join("schema.sql")), "type": 2}]}),
    );
    let cleared = loop {
        let published = client.notification("textDocument/publishDiagnostics");
        if published["uri"] == old.as_str() {
            break published;
        }
    };
    assert_eq!(cleared["diagnostics"], json!([]));
    client.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_check_of_an_older_version_is_dropped() {
    let mut client = Client::start(&json!({}));
    client.open("file:///work/q.py", "bad hold\n");
    while !HELD.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
    client.change("file:///work/q.py", 2, "bad warned\n");
    client.hover("file:///nowhere/q.py", 0, 0);
    HOLD.store(true, Ordering::SeqCst);
    let published = client.notification("textDocument/publishDiagnostics");
    assert_eq!(published["version"], 2);
    assert_eq!(published["diagnostics"][0]["severity"], 2);
    client.shutdown();
}

#[test]
fn a_check_of_a_closed_buffer_is_dropped() {
    let mut client = Client::start(&json!({}));
    client.open("file:///work/q.py", "pause\n");
    while !PAUSED.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
    client.open("file:///work/r.py", "bad\n");
    client.notify(
        "textDocument/didClose",
        json!({"textDocument": {"uri": "file:///work/r.py"}}),
    );
    client.hover("file:///nowhere/q.py", 0, 0);
    RESUME.store(true, Ordering::SeqCst);
    let published = client.notification("textDocument/publishDiagnostics");
    assert_eq!(published["uri"], "file:///work/r.py");
    assert_eq!(published["diagnostics"], json!([]));
    let published = client.notification("textDocument/publishDiagnostics");
    assert_eq!(published["uri"], "file:///work/q.py");
    client.shutdown();
}

#[test]
fn an_open_file_keeps_its_own_breaking_changes() {
    let root = std::env::temp_dir().join(format!("sqlty-lsp-open-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("old.py"), "q = bio\n").unwrap();
    let folder = uri(&root);
    let old = uri(&root.join("old.py"));
    let mut client = Client::with(
        &json!({}),
        &json!([{"uri": folder, "name": "work"}]),
        &json!({"breaking": {"against": "main"}}),
    );
    let published = client.open_checked(old.as_str(), "ok\n");
    assert_eq!(published["uri"], old.as_str());
    assert_eq!(published["version"], 1);
    client.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn stdio_serves_standard_input_and_output() {
    const NAME: &str = "stdio_serves_standard_input_and_output";
    if std::env::var_os("SQLTY_LSP_STDIO").is_some() {
        sqlty_lsp::stdio(|_: &Path, _: &Settings| Ok(Plain)).unwrap();
        return;
    }
    let mut server = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", NAME, "--nocapture"])
        .env("SQLTY_LSP_STDIO", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    for message in [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ] {
        let body = message.to_string();
        io::Write::write_all(
            &mut input,
            format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes(),
        )
        .unwrap();
    }
    drop(input);
    let output = server.wait_with_output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains(r#""id":2,"result":null"#));
}

#[test]
fn views_ctes_joins_and_functions_have_their_own_kinds_and_details() {
    let mut client = Client::start(&json!({}));
    let text = "t = \"--sql\\nSELECT * FROM user\"\n\
                q = \"--sql\\nSELECT * FROM active\"\n\
                r = \"--sql\\nWITH c AS (SELECT 1 AS a) SELECT * FROM c\"\n\
                s = \"--sql\\nSELECT * FROM orders o JOIN us\"\n\
                f = \"--sql\\nSELECT uppe\"\n\
                g = \"--sql\\nSELECT greet\"\n";
    client.open_checked("file:///work/q.py", text);
    let mut found = Vec::new();
    for (line, character) in [(0, 27), (1, 29), (2, 53), (3, 40), (4, 22), (5, 23)] {
        let list = client.complete("file:///work/q.py", line, character);
        let item = list["items"][0].clone();
        let resolved = client.request("completionItem/resolve", item.clone());
        found.push((
            item["label"].clone(),
            item["kind"].clone(),
            item["textEdit"]["newText"].clone(),
            resolved["detail"].clone(),
        ));
    }
    assert_eq!(
        found,
        [
            (
                json!("users"),
                json!(22),
                json!("users"),
                json!("table in public")
            ),
            (
                json!("active"),
                json!(22),
                json!("active"),
                json!("view in public")
            ),
            (json!("c"), json!(9), json!("c"), json!("CTE of the query")),
            (
                json!("users ON users.id = o.user_id"),
                json!(22),
                json!("users ON users.id = o.user_id"),
                json!("join on a foreign key in public")
            ),
            (
                json!("upper"),
                json!(3),
                json!("upper("),
                json!("upper(text) -> text (+2 more)")
            ),
            (
                json!("greeting"),
                json!(3),
                json!("greeting("),
                json!("function in public")
            ),
        ]
    );
    client.shutdown();
}

#[test]
fn an_item_without_data_resolves_to_itself() {
    let mut client = Client::start(&json!({}));
    let item = json!({"label": "x", "detail": "y"});
    assert_eq!(client.request("completionItem/resolve", item.clone()), item);
    client.shutdown();
}

#[test]
fn positions_count_units_of_the_agreed_encoding() {
    let text = "\u{e9} = 1\nx = '\u{1d11e}' + bad\n";
    for (capabilities, character) in [(json!({}), 11), (utf8(), 13)] {
        let mut client = Client::start(&capabilities);
        let published = client.open_checked("file:///work/q.py", text);
        assert_eq!(
            published["diagnostics"][0]["range"]["start"],
            json!({"line": 1, "character": character})
        );
        let range =
            json!({"start": {"line": 9, "character": 0}, "end": {"line": 9, "character": 0}});
        let params = json!({"textDocument": {"uri": "file:///work/q.py"}, "range": range, "context": {"diagnostics": [], "only": ["source.fixAll"]}});
        let actions = client.request("textDocument/codeAction", params);
        let edit = &actions[0]["edit"]["documentChanges"][0]["edits"][0];
        assert_eq!(edit["range"]["start"]["character"], character);
        client.shutdown();
    }
}

#[test]
fn a_format_edit_replaces_only_the_changed_span() {
    let mut client = Client::start(&json!({}));
    let range = json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}});
    let mut edit = |text: &str| {
        client.open_checked("file:///work/q.py", text);
        let params = json!({"textDocument": {"uri": "file:///work/q.py"}, "range": range, "context": {"diagnostics": [], "only": ["source.format"]}});
        let actions = client.request("textDocument/codeAction", params);
        let edit = &actions[0]["edit"]["documentChanges"][0]["edits"][0];
        (edit["newText"].clone(), edit["range"].clone())
    };
    let at = |character| json!({"line": 0, "character": character});
    assert_eq!(
        edit("x=1\n"),
        (json!(" = "), json!({"start": at(1), "end": at(2)}))
    );
    assert_eq!(
        edit("y"),
        (json!("\n"), json!({"start": at(1), "end": at(1)})),
        "only appended"
    );
    client.shutdown();
}

#[test]
fn a_path_with_spaces_round_trips_and_an_untitled_buffer_has_none() {
    let mut client = Client::start(&json!({}));
    let path = std::env::temp_dir().join("a dir").join("\u{fc}.py");
    let file = uri(&path);
    assert!(file.contains("a%20dir/%C3%BC.py"), "{file}");
    let published = client.open_checked(&file, "ab bad\n");
    assert_eq!(published["uri"], file.as_str());
    let crashed = path.with_file_name("crash.py");
    client.open(&uri(&crashed), "crash\n");
    let logged = client.notification("window/logMessage");
    assert_eq!(
        logged["message"],
        format!("sqlty: checking {}: Traceback: crash", crashed.display())
    );
    client.open("untitled:Untitled-1", "bad\n");
    let params = json!({"textDocument": {"uri": file}, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "context": {"diagnostics": [], "only": ["source.fixAll"]}});
    let actions = client.request("textDocument/codeAction", params);
    assert_eq!(
        actions[0]["edit"]["documentChanges"][0]["edits"][0]["newText"],
        "goo"
    );
    let untitled = json!({"textDocument": {"uri": "untitled:Untitled-1"}, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "context": {"diagnostics": [], "only": ["source.fixAll"]}});
    assert_eq!(
        client.request("textDocument/codeAction", untitled),
        json!([])
    );
    client.shutdown();
}

#[test]
fn helper_strings_follow_an_edit_and_are_dropped_with_it() {
    let mut client = Client::start(&json!({}));
    let text = "run(\"SELECT * FROM us\")\nrun(\"SELECT * FROM us\")\n";
    let uri = "file:///work/q.py";
    client.open_checked(uri, text);
    client.change(uri, 2, &format!("# stall\n{text}"));
    assert_eq!(labels(&client.complete(uri, 1, 21)), json!(["users"]));
    assert_eq!(labels(&client.complete(uri, 2, 21)), json!(["users"]));
    client.change(uri, 3, &format!("# stall\n# note\n{text}"));
    assert_eq!(labels(&client.complete(uri, 2, 21)), json!(["users"]));
    assert_eq!(labels(&client.complete(uri, 3, 21)), json!(["users"]));
    client.change(uri, 4, "# stall\nrun(1)\nrun(\"SELECT * FROM us\")\n");
    assert_eq!(client.complete(uri, 1, 5), Value::Null);
    assert_eq!(labels(&client.complete(uri, 2, 21)), json!(["users"]));
    UNSTALL.store(true, Ordering::SeqCst);
    client.shutdown();
}

#[test]
fn a_span_inside_a_character_is_reported_at_the_character() {
    let mut client = Client::start(&json!({}));
    let published = client.open_checked("file:///work/q.py", "\u{e9}mid\n");
    assert_eq!(
        published["diagnostics"][0]["range"],
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 4}})
    );
    client.shutdown();
}

#[test]
fn a_cursor_past_the_last_line_or_after_wide_characters_is_located() {
    let uri = "file:///work/q.py";
    let text = "q = \"--sql\\nSELECT \u{e9}, u. FROM users u\"\n";
    for (capabilities, character) in [(json!({}), 24), (utf8(), 25)] {
        let mut client = Client::start(&capabilities);
        client.open_checked(uri, text);
        assert_eq!(
            labels(&client.complete(uri, 0, character)),
            json!(["id", "name"])
        );
        assert_eq!(client.complete(uri, 99, 0), Value::Null);
        client.shutdown();
    }
}

#[test]
fn a_buffer_closed_as_its_check_ends_is_left_with_no_diagnostics() {
    let client = Client::start(&json!({}));
    let uris: Vec<String> = (0..100).map(|i| format!("file:///work/q{i}.py")).collect();
    for uri in &uris {
        CLOSING_RESUME.store(false, Ordering::SeqCst);
        CLOSING_PAUSED.store(false, Ordering::SeqCst);
        client.open(uri, "bad closing\n");
        while !CLOSING_PAUSED.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        CLOSING_RESUME.store(true, Ordering::SeqCst);
        client.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
        while CLOSING_PAUSED.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
    }
    let mut last = std::collections::HashMap::new();
    for published in client.finish() {
        if published.method == "textDocument/publishDiagnostics" {
            last.insert(published.params["uri"].clone(), published.params);
        }
    }
    for uri in &uris {
        assert_eq!(last[&json!(uri)]["diagnostics"], json!([]), "{uri}");
    }
}

fn frame(body: &str) -> String {
    format!("Content-Length: {}\r\n\r\n{body}", body.len())
}

fn framed(messages: &[Value]) -> String {
    messages
        .iter()
        .map(|message| frame(&message.to_string()))
        .collect()
}

fn served(input: &str) -> (Result<(), String>, String) {
    let (mut answers, output) = io::pipe().unwrap();
    let result = serve(
        Cursor::new(input.as_bytes().to_vec()),
        output,
        |_: &Path, _: &Settings| -> Result<Fake, String> { Err(String::new()) },
    )
    .map_err(|error| error.to_string());
    let mut text = String::new();
    answers.read_to_string(&mut text).unwrap();
    (result, text)
}

fn initialize() -> Value {
    let folders = json!([{"uri": "file:///work", "name": "work"}]);
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"capabilities": {}, "workspaceFolders": folders}})
}

#[test]
fn requests_before_initialize_are_refused() {
    let input = framed(&[
        json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
        json!({"jsonrpc": "2.0", "id": 7, "method": "textDocument/hover", "params": {}}),
    ]);
    let (result, answers) = served(&input);
    assert_eq!(result, Err("the client left before initialize".to_string()));
    assert!(
        answers.contains(r#""id":7,"error":{"code":-32002"#),
        "{answers}"
    );
}

#[test]
fn text_in_any_key_order_and_bad_changes_are_read() {
    let uri = "file:///work/q.py";
    let text = "q = \"--sql\\nSELECT 1 FROM users\"\n";
    let params_first = |method: &str, params: Value| {
        frame(&format!(
            r#"{{"params":{params},"jsonrpc":"2.0","method":"{method}"}}"#
        ))
    };
    let opened =
        json!({"textDocument": {"uri": uri, "languageId": "python", "version": 1, "text": ""}});
    let changed =
        json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": text}]});
    let input = framed(&[
        initialize(),
        json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
    ]) + &params_first("textDocument/didOpen", opened)
        + &params_first("textDocument/didChange", changed)
        + &framed(&[
            json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {
                "textDocument": {"uri": uri, "version": 3}, "contentChanges": 5}}),
            json!({"jsonrpc": "2.0", "id": 9, "result": null}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "textDocument/didOpen", "params": 5}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ]);
    let (result, answers) = served(&input);
    assert_eq!(result, Ok(()));
    assert!(answers.contains(r#""id":3,"result":null"#), "{answers}");
    assert!(answers.contains(r#""id":4,"error""#), "{answers}");
}

#[test]
fn exit_without_shutdown_stops_the_server() {
    let input = framed(&[initialize(), json!({"jsonrpc": "2.0", "method": "exit"})]);
    assert_eq!(served(&input).0, Ok(()));
}

#[test]
fn malformed_frames_are_errors() {
    for (input, error) in [
        ("Content-Length: 2\n\n{}".to_string(), "malformed header"),
        ("Content-Length\r\n\r\n{}".to_string(), "malformed header"),
        ("Content-Length: x\r\n\r\n".to_string(), "invalid digit"),
        (
            "Content-Type: json\r\n\r\n{}".to_string(),
            "no Content-Length",
        ),
        (frame("[]"), "invalid length"),
        (frame("{"), "EOF"),
    ] {
        let (result, _) = served(&input);
        let found = result.err().unwrap_or_default();
        assert!(found.contains(error), "{input:?}: {found}");
    }
}
