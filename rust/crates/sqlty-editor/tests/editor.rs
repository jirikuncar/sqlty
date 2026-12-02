//! The LSP answers of the editor features, through the public API.

#![expect(clippy::unwrap_used, reason = "a malformed answer fails the test")]

use std::str::FromStr;

use lsp_types::{CompletionItem, Position, PositionEncodingKind, Range, TextEdit, Uri};
use serde_json::{json, Value};
use sqlty_editor::{
    completion, diagnostic, diff, hover, legend, location, quick_fix, resolve, signature_help,
    tokens, Diagnostic, Edit, LineIndex, Related, Severity,
};
use sqlty_python::rules::Rule;
use sqlty_sql::analyzer::{self, Candidate, CandidateKind, Completions, Definition};
use sqlty_sql::highlight::Highlight;

fn uri() -> Uri {
    Uri::from_str("file:///q.py").unwrap()
}

fn utf16() -> PositionEncodingKind {
    PositionEncodingKind::UTF16
}

#[test]
fn positions_count_in_the_client_encoding() {
    let text = "aé𝄞b\nxy";
    let utf8 = LineIndex::new(text, &PositionEncodingKind::UTF8);
    let units = LineIndex::new(text, &utf16());
    assert_eq!(utf8.text(), text);
    assert_eq!(utf8.position(8), Position::new(0, 8));
    assert_eq!(units.position(8), Position::new(0, 5));
    assert_eq!(units.position(5), Position::new(0, 2));
    assert_eq!(units.position(100), Position::new(1, 2));
    assert_eq!(
        units.range(9, 11),
        Range::new(Position::new(1, 0), Position::new(1, 2))
    );
    assert_eq!(units.offset(Position::new(0, 4)), 7);
    assert_eq!(utf8.offset(Position::new(0, 3)), 3);
    assert_eq!(units.offset(Position::new(0, 9)), 9);
    assert_eq!(units.offset(Position::new(1, 9)), 11);
    assert_eq!(units.offset(Position::new(7, 0)), 11);
}

#[test]
fn a_diff_replaces_what_lies_between_the_common_ends() {
    let index = LineIndex::new("SELECT a FROM t", &utf16());
    assert_eq!(diff("SELECT a FROM t", "SELECT a FROM t", &index), None);
    assert_eq!(
        diff("SELECT a FROM t", "SELECT ab FROM t", &index),
        Some(TextEdit::new(
            Range::new(Position::new(0, 8), Position::new(0, 8)),
            "b".to_string()
        ))
    );
    assert_eq!(
        diff("SELECT a FROM t", "SELECT a", &index).unwrap().range,
        Range::new(Position::new(0, 8), Position::new(0, 15))
    );
}

fn candidate(label: &str, kind: CandidateKind) -> Candidate {
    Candidate {
        label: label.to_string(),
        kind,
        detail: None,
        sql_type: None,
        nullable: None,
        description: None,
    }
}

fn candidates() -> Vec<Candidate> {
    let detailed = |label, kind, detail: &str| Candidate {
        detail: Some(detail.to_string()),
        ..candidate(label, kind)
    };
    let typed = |label, kind, nullable| Candidate {
        sql_type: Some("TEXT".to_string()),
        nullable,
        ..candidate(label, kind)
    };
    vec![
        detailed("users", CandidateKind::Table, "public"),
        candidate("active", CandidateKind::View),
        candidate("recent", CandidateKind::Cte),
        Candidate {
            description: Some("The name.".to_string()),
            ..detailed("name", CandidateKind::Column, "users")
        },
        typed("email", CandidateKind::Column, Some(true)),
        typed("id", CandidateKind::Result, Some(false)),
        candidate("orders", CandidateKind::Join),
        detailed("lower", CandidateKind::Function, "lower(text)"),
        typed("now", CandidateKind::Function, None),
        detailed("ORDER BY", CandidateKind::Keyword, "ORDER BY ${1}"),
        candidate("FROM", CandidateKind::Keyword),
        candidate("'a'", CandidateKind::Value),
    ]
}

fn found() -> Completions {
    Completions {
        candidates: candidates(),
        replace: 7..8,
        incomplete: true,
    }
}

fn data(items: &Value) -> Vec<(String, String)> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let item: CompletionItem = serde_json::from_value(item.clone()).unwrap();
            let item = serde_json::to_value(resolve(item)).unwrap();
            (
                item["detail"].as_str().unwrap().to_string(),
                item["documentation"]["value"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn completion_items_say_what_each_candidate_is() {
    let index = LineIndex::new("SELECT n", &utf16());
    let list = completion(found(), &index, false);
    assert_eq!(list["isIncomplete"], true);
    assert_eq!(
        data(&list["items"]),
        [
            ("table in public", "`users`: table in public"),
            ("view", "`active`: view"),
            ("CTE of the query", "`recent`: CTE of the query"),
            (
                "column in users",
                "Column of `users`: `column in users`\n\nThe name."
            ),
            ("TEXT NULL", "`email`: TEXT NULL"),
            ("TEXT NOT NULL", "`id`: TEXT NOT NULL"),
            ("join on a foreign key", "`orders`: join on a foreign key"),
            ("lower(text)", "`lower`: lower(text)"),
            ("TEXT", "`now`: TEXT"),
            ("clause", "`ORDER BY`: clause"),
            ("keyword", "`FROM`: keyword"),
            ("value of the column", "`'a'`: value of the column"),
        ]
        .map(|(detail, docs)| (detail.to_string(), docs.to_string()))
    );
    let edits: Vec<_> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["textEdit"]["newText"].as_str().unwrap())
        .collect();
    assert_eq!(edits[7..10], ["lower(", "now(", "ORDER BY ${1}"]);
    assert_eq!(list["items"][9]["insertTextFormat"], 2);
    assert_eq!(list["items"][0]["kind"], 22);
    assert_eq!(list["items"][2]["kind"], 9);
    assert_eq!(list["items"][11]["kind"], 20);
}

#[test]
fn an_edit_range_goes_once_into_the_defaults() {
    let index = LineIndex::new("SELECT n", &utf16());
    let list = completion(found(), &index, true);
    assert_eq!(
        list["itemDefaults"]["editRange"],
        json!({"start": {"line": 0, "character": 7}, "end": {"line": 0, "character": 8}})
    );
    assert_eq!(list["items"][0].get("textEditText"), None);
    assert_eq!(list["items"][7]["textEditText"], "lower(");
    assert_eq!(
        resolve(CompletionItem::default()),
        CompletionItem::default()
    );
}

fn finding(rule: &str, severity: Severity) -> Diagnostic {
    Diagnostic {
        rule: rule.to_string(),
        message: "Unused".to_string(),
        severity,
        start: 0,
        end: 6,
        fix: Vec::new(),
        source: None,
        related: Vec::new(),
    }
}

#[test]
fn diagnostics_link_their_rule_and_tag_unused_code() {
    let index = LineIndex::new("WITH a AS (SELECT 1)\nSELECT 2", &utf16());
    let plain = diagnostic(&finding("unused-cte", Severity::Error), &uri(), &index);
    assert_eq!(
        serde_json::to_value(&plain).unwrap(),
        json!({
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 6}},
            "severity": 1,
            "code": "unused-cte",
            "codeDescription": {"href": "https://sqlty.kuncar.dev/reference/rules/unused-cte/"},
            "source": "sqlty",
            "message": "Unused",
            "tags": [1],
        })
    );
    let related = Diagnostic {
        source: Some("sqlty breaking".to_string()),
        related: vec![Related {
            start: 21,
            end: 27,
            message: "here".to_string(),
        }],
        ..finding("select-star", Severity::Warning)
    };
    let found = serde_json::to_value(diagnostic(&related, &uri(), &index)).unwrap();
    assert_eq!(found["severity"], 2);
    assert_eq!(found["source"], "sqlty breaking");
    assert_eq!(found.get("tags"), None);
    assert_eq!(
        found["relatedInformation"][0]["location"]["range"]["start"],
        json!({"line": 1, "character": 0})
    );
}

#[test]
fn a_quick_fix_applies_the_edits_of_its_diagnostic() {
    let index = LineIndex::new("SELECT *", &utf16());
    let none = finding("select-star", Severity::Warning);
    assert_eq!(quick_fix(&none, &uri(), Some(1), &index), None);
    let fixable = Diagnostic {
        fix: vec![Edit {
            start: 7,
            end: 8,
            replacement: "id".to_string(),
        }],
        ..none
    };
    let action = serde_json::to_value(quick_fix(&fixable, &uri(), Some(3), &index)).unwrap();
    assert_eq!(action["title"], "Fix select-star");
    assert_eq!(action["isPreferred"], true);
    assert_eq!(
        action["edit"]["documentChanges"][0],
        json!({
            "textDocument": {"uri": "file:///q.py", "version": 3},
            "edits": [{
                "range": {"start": {"line": 0, "character": 7}, "end": {"line": 0, "character": 8}},
                "newText": "id",
            }],
        })
    );
}

fn checked(severity: sqlty_python::rules::Severity) -> sqlty_python::checker::Diagnostic {
    sqlty_python::checker::Diagnostic {
        rule: Rule::parse("select-star").unwrap(),
        message: "star".to_string(),
        severity,
        line: 1,
        span: 2..3,
        fix: vec![sqlty_python::edit::Edit {
            range: 2..3,
            replacement: "id".to_string(),
        }],
        related: vec![sqlty_python::checker::Related {
            message: "there".to_string(),
            line: 1,
            span: 4..5,
        }],
    }
}

#[test]
fn checker_diagnostics_keep_their_spans_fix_and_related_places() {
    let found = checked(sqlty_python::rules::Severity::Warn);
    let error = checked(sqlty_python::rules::Severity::Error);
    assert_eq!(
        Diagnostic::from(found),
        Diagnostic {
            rule: "select-star".to_string(),
            message: "star".to_string(),
            severity: Severity::Warning,
            start: 2,
            end: 3,
            fix: vec![Edit {
                start: 2,
                end: 3,
                replacement: "id".to_string()
            }],
            source: None,
            related: vec![Related {
                start: 4,
                end: 5,
                message: "there".to_string()
            }],
        }
    );
    assert_eq!(Diagnostic::from(error).severity, Severity::Error);
}

#[test]
fn hover_and_signature_help_answer_in_markdown() {
    let index = LineIndex::new("SELECT id", &utf16());
    let found = hover(
        analyzer::Hover {
            range: 7..9,
            contents: "`id`".to_string(),
        },
        &index,
    );
    assert_eq!(
        serde_json::to_value(found).unwrap(),
        json!({
            "contents": {"kind": "markdown", "value": "`id`"},
            "range": {"start": {"line": 0, "character": 7}, "end": {"line": 0, "character": 9}},
        })
    );
    let sql = "SELECT lower(";
    let mut help = analyzer::signature_help(sql, sql.len(), "postgres", None).unwrap();
    let answer = signature_help(&help);
    assert_eq!(answer.active_parameter, Some(0));
    assert!(answer.signatures[0].label.starts_with("lower("));
    help.active_parameter = None;
    let past = help.signatures[help.active_signature].parameters.len();
    assert_eq!(
        signature_help(&help).active_parameter,
        Some(u32::try_from(past).unwrap())
    );
}

#[test]
fn a_definition_points_into_the_query_or_its_schema_file() {
    let index = LineIndex::new("SELECT 1 AS a", &utf16());
    let file = |name: &&str| Uri::from_str(&format!("file:///{name}")).ok();
    let none: Option<(&str, &[(&str, usize)])> = None;
    let local = location(
        Definition::Query(12..13),
        &uri(),
        &index,
        none,
        file,
        &utf16(),
    );
    assert_eq!(
        local.unwrap().range,
        Range::new(Position::new(0, 12), Position::new(0, 13))
    );
    let sql = "CREATE TABLE a (x INT);\nCREATE TABLE b (\n  y INT\n);";
    let files: &[(&str, usize)] = &[("a.sql", 0), ("b.sql", 24)];
    let at = |start: usize, end: usize, files| {
        location(
            Definition::Schema(start..end),
            &uri(),
            &index,
            Some((sql, files)),
            file,
            &utf16(),
        )
    };
    let found = at(43, 44, files).unwrap();
    assert_eq!(found.uri.as_str(), "file:///b.sql");
    assert_eq!(
        found.range,
        Range::new(Position::new(1, 2), Position::new(1, 3))
    );
    assert_eq!(at(13, 14, files).unwrap().uri.as_str(), "file:///a.sql");
    assert_eq!(at(43, 44, &[]), None);
    assert_eq!(
        location(
            Definition::Schema(13..14),
            &uri(),
            &index,
            Some((sql, files)),
            |_| None,
            &utf16(),
        ),
        None
    );
    assert_eq!(
        location(
            Definition::Query(0..1),
            &uri(),
            &index,
            none,
            |_: &&str| None,
            &utf16(),
        )
        .unwrap()
        .uri,
        uri()
    );
    assert_eq!(at(0, 1, &[("a.sql", 99)]), None);
    assert_eq!(at(0, 1, &[("a.sql", 0), ("b.sql", 999)]), None);
}

#[test]
fn tokens_split_at_line_ends_and_count_from_the_previous_one() {
    let text = "SELECT 'a\n\nb', x -- c";
    let index = LineIndex::new(text, &utf16());
    let found = tokens(
        [
            (0..6, Highlight::Keyword),
            (7..13, Highlight::String),
            (15..16, Highlight::Function { builtin: true }),
            (17..21, Highlight::Column { deprecated: true }),
        ],
        &index,
    );
    let types = legend().token_types;
    let data: Vec<_> = found
        .data
        .iter()
        .map(|token| {
            (
                token.delta_line,
                token.delta_start,
                token.length,
                types[token.token_type as usize].as_str(),
                token.token_modifiers_bitset,
            )
        })
        .collect();
    assert_eq!(
        data,
        [
            (0, 0, 6, "keyword", 0),
            (0, 7, 2, "string", 0),
            (2, 0, 2, "string", 0),
            (0, 4, 1, "function", 2),
            (0, 2, 4, "property", 4),
        ]
    );
    assert_eq!(legend().token_modifiers.len(), 3);
}
