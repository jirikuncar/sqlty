use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionItemLabelDetails, CompletionList,
    CompletionTextEdit, Documentation, InsertTextFormat, MarkupContent, MarkupKind, TextEdit,
};
use serde_json::{json, Value};
use sqlty_sql::analyzer::{Candidate, CandidateKind, Completions};

use super::text::LineIndex;

/// The candidates of [`sqlty_sql::analyzer::complete`] as a completion list, kept in the
/// engine's order. Each item carries its detail and documentation in `data` for
/// [`resolve`]. With `edit_range`, the range goes once into `itemDefaults` and an item
/// whose text differs from its label says so in `textEditText`.
pub fn completion(found: Completions, index: &LineIndex<'_>, edit_range: bool) -> Value {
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
        return serde_json::to_value(list).unwrap_or_default();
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
    json!({
        "isIncomplete": found.incomplete,
        "itemDefaults": {"editRange": range},
        "items": items,
    })
}

/// `item` with the detail and documentation [`completion`] left in its `data`.
pub fn resolve(mut item: CompletionItem) -> CompletionItem {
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
