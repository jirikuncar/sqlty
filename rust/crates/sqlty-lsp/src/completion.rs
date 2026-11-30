//! `textDocument/completion` and `completionItem/resolve`, answered on the protocol thread.
//!
//! The check worker leaves with each buffer the [`CompletionContext`] its last check read
//! (schema, dialect, helper strings), the [`CompletionContext`](crate::CompletionContext); a request reads it and the current text, so it never
//! waits behind a check. A schema reload swaps the context; a request holds its own `Arc`.

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionItemLabelDetails, CompletionList,
    CompletionParams, CompletionTextEdit, Documentation, InsertTextFormat, MarkupContent,
    MarkupKind, PositionEncodingKind, TextEdit,
};
use serde_json::{json, Value};
use sqlty_python::locate::{self, Queries};
use sqlty_python::rewriter::ImportStyle;
use sqlty_sql::analyzer::{Candidate, CandidateKind};

use crate::text::LineIndex;
use crate::Document;

/// Items a response holds at most; with more, the list is incomplete and the client asks
/// again as the word grows.
const LIMIT: usize = 200;

/// The completions at the cursor of `params` in `document`; `None` outside a checked query,
/// or before the buffer's first check. With `edit_range`, the client takes the range they
/// replace once for the list, instead of an edit on each item.
pub(crate) fn complete(
    document: &Document,
    params: &CompletionParams,
    encoding: &PositionEncodingKind,
    edit_range: bool,
) -> Option<Value> {
    let (checked, context) = document.completion.as_ref()?;
    let text = &document.text;
    let index = LineIndex::new(text, encoding);
    let offset = index.offset(params.text_document_position.position);
    let style = ImportStyle::parse(context.import_style.as_deref()).ok()?;
    let starts = moved(&context.helper_starts, checked, text);
    let queries = Queries::new(text, &style, &starts);
    let schema = context.schema.as_deref();
    let found = locate::complete(&queries, offset, &context.dialect, schema, LIMIT)?;
    let range = index.range(found.replace.start, found.replace.end);
    let items = found
        .candidates
        .into_iter()
        .enumerate()
        .map(|(rank, candidate)| item(candidate, rank));
    if !edit_range {
        let items = items
            .map(|(mut item, new_text)| {
                item.text_edit = Some(CompletionTextEdit::Edit(TextEdit::new(range, new_text)));
                item
            })
            .collect();
        let list = CompletionList {
            is_incomplete: found.incomplete,
            items,
        };
        return serde_json::to_value(list).ok();
    }
    let items: Vec<Value> = items
        .map(|(item, new_text)| {
            let inserts_label = new_text == item.label;
            let mut item = serde_json::to_value(item).unwrap_or_default();
            if !inserts_label {
                item["textEditText"] = new_text.into();
            }
            item
        })
        .collect();
    Some(json!({
        "isIncomplete": found.incomplete,
        "itemDefaults": {"editRange": range},
        "items": items,
    }))
}

/// `item` with the detail and documentation `complete` left in its data.
pub(crate) fn resolve(mut item: CompletionItem) -> CompletionItem {
    if let Some(data) = item.data.take() {
        item.detail = data[0].as_str().map(str::to_string);
        item.documentation = data[1].as_str().map(|value| {
            Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                value: value.to_string(),
            })
        });
    }
    item
}

/// The item of `candidate`, and the text it puts in place of the word at the cursor.
fn item(mut candidate: Candidate, rank: usize) -> (CompletionItem, String) {
    let (kind, documentation) = match candidate.kind {
        CandidateKind::Table => (CompletionItemKind::STRUCT, "table"),
        CandidateKind::View => (CompletionItemKind::STRUCT, "view"),
        CandidateKind::Cte => (CompletionItemKind::MODULE, "CTE of the query"),
        CandidateKind::Column => (CompletionItemKind::FIELD, "column"),
        CandidateKind::Join => (CompletionItemKind::STRUCT, "join on a foreign key"),
        CandidateKind::Function => (CompletionItemKind::FUNCTION, "function"),
        CandidateKind::Keyword if candidate.detail.is_some() => {
            (CompletionItemKind::SNIPPET, "clause")
        }
        CandidateKind::Keyword => (CompletionItemKind::KEYWORD, "keyword"),
        CandidateKind::Result => (CompletionItemKind::FIELD, "result column"),
        CandidateKind::Value => (CompletionItemKind::ENUM_MEMBER, "value of the column"),
    };
    let snippet = (candidate.kind == CandidateKind::Keyword)
        .then(|| candidate.detail.take())
        .flatten();
    let function = candidate.kind == CandidateKind::Function;
    let nullability = match candidate.nullable {
        Some(true) => " NULL",
        Some(false) => " NOT NULL",
        None => "",
    };
    let detail = match (&candidate.sql_type, &candidate.detail) {
        (_, Some(signature)) if function && signature.contains('(') => signature.clone(),
        (Some(sql_type), _) => format!("{sql_type}{nullability}"),
        (None, Some(schema)) => format!("{documentation} in {schema}"),
        (None, None) => documentation.to_string(),
    };
    let documentation = match &candidate.detail {
        Some(source) if candidate.kind == CandidateKind::Column => {
            format!("Column of `{source}`: `{detail}`")
        }
        _ => format!("`{}`: {detail}", candidate.label),
    };
    let documentation = match &candidate.description {
        Some(description) => format!("{documentation}\n\n{description}"),
        None => documentation,
    };
    let new_text = match snippet {
        Some(ref snippet) => snippet.clone(),
        None if function => format!("{}(", candidate.label),
        None => candidate.label.clone(),
    };
    let item = CompletionItem {
        kind: Some(kind),
        label_details: candidate
            .detail
            .clone()
            .map(|source| CompletionItemLabelDetails {
                detail: None,
                description: Some(source),
            }),
        sort_text: Some(format!("{rank:04}")),
        insert_text_format: snippet.is_some().then_some(InsertTextFormat::SNIPPET),
        data: Some(json!([detail, documentation])),
        label: candidate.label,
        ..CompletionItem::default()
    };
    (item, new_text)
}

/// `starts`, offsets into `old`, as offsets into `new`: those before the first changed
/// byte stay, those after the last move with it, and those in between are dropped.
pub(crate) fn moved(starts: &[usize], old: &str, new: &str) -> Vec<usize> {
    let (old, new) = (old.as_bytes(), new.as_bytes());
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    starts
        .iter()
        .filter_map(|&start| {
            if start < prefix {
                Some(start)
            } else if start >= old.len() - suffix {
                Some(start + new.len() - old.len())
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use lsp_types::{CompletionItem, CompletionItemKind};
    use sqlty_sql::analyzer::{Candidate, CandidateKind};

    use super::{item, moved, resolve};

    #[test]
    fn each_kind_of_candidate_has_its_icon_and_detail() {
        let found: Vec<_> = [
            (CandidateKind::View, Some("public")),
            (CandidateKind::Cte, None),
            (CandidateKind::Join, Some("public")),
            (CandidateKind::Function, Some("upper(text) -> text")),
            (CandidateKind::Function, Some("public")),
        ]
        .into_iter()
        .map(|(kind, detail)| {
            let candidate = Candidate {
                label: "x".to_string(),
                kind,
                detail: detail.map(str::to_string),
                sql_type: None,
                nullable: None,
                description: None,
            };
            let (item, text) = item(candidate, 0);
            (item.kind, item.data.unwrap()[0].clone(), text)
        })
        .collect();
        assert_eq!(
            found,
            [
                (
                    Some(CompletionItemKind::STRUCT),
                    "view in public".into(),
                    "x".into()
                ),
                (
                    Some(CompletionItemKind::MODULE),
                    "CTE of the query".into(),
                    "x".into()
                ),
                (
                    Some(CompletionItemKind::STRUCT),
                    "join on a foreign key in public".into(),
                    "x".into()
                ),
                (
                    Some(CompletionItemKind::FUNCTION),
                    "upper(text) -> text".into(),
                    "x(".into()
                ),
                (
                    Some(CompletionItemKind::FUNCTION),
                    "function in public".into(),
                    "x(".into()
                ),
            ]
        );
    }

    #[test]
    fn an_item_without_data_resolves_to_itself() {
        let item = CompletionItem::new_simple("x".to_string(), "y".to_string());
        assert_eq!(resolve(item.clone()), item);
    }

    #[test]
    fn helper_strings_follow_an_edit() {
        let old = "a(\"x\")\nb(\"y\")\n";
        let new = "a(\"x\")\n# note\nb(\"y\")\n";
        assert_eq!(moved(&[2, 9], old, new), [2, 16]);
        assert_eq!(moved(&[2, 9], old, old), [2, 9]);
        assert_eq!(
            moved(&[2, 9], old, "a(\"x\")\nc(1)\n"),
            [2],
            "the string is gone"
        );
    }
}
