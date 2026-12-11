use lsp_types::{PositionEncodingKind, SemanticTokens};
use std::ops::Range;

use sqlty_python::locate::Queries;
use sqlty_python::rewriter::ImportStyle;
use sqlty_python::tagged::Tags;
use sqlty_sql::analyzer::{statement_ranges, SchemaData};
use sqlty_sql::highlight::{highlight, Highlight};

use crate::editor::LineIndex;
use crate::features::moved;
use crate::model::CompletionContext;
use crate::session::Document;

pub(crate) fn tokens(
    document: &Document,
    tags: &Tags,
    encoding: &PositionEncodingKind,
    within: Option<lsp_types::Range>,
) -> SemanticTokens {
    let text = &document.text;
    let index = LineIndex::new(text, encoding);
    let within = within.map_or(0..text.len(), |range| {
        index.offset(range.start)..index.offset(range.end)
    });
    let (starts, dialect, style) = reading(document.completion.as_ref(), text);
    let schema = document
        .completion
        .as_ref()
        .and_then(|(_, context)| context.schema.as_deref());
    let found = match document.language.as_str() {
        "python" => {
            let Ok(style) = ImportStyle::parse(style.as_deref()) else {
                return SemanticTokens::default();
            };
            Queries::new(text, &style, &starts).highlights_within(&dialect, schema, within)
        }
        "sql" if document.completion.is_some() => statements(text, &dialect, schema, within),
        "sql" => return SemanticTokens::default(),
        _ => Queries::tagged(text, tags, &dialect).highlights_within(&dialect, schema, within),
    };
    crate::editor::tokens(found, &index)
}

fn statements(
    text: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
    within: Range<usize>,
) -> Vec<(Range<usize>, Highlight)> {
    let mut found = Vec::new();
    let mut start = 0;
    let ends = statement_ranges(text, dialect)
        .into_iter()
        .map(|statement| statement.end)
        .chain([text.len()]);
    for end in ends {
        let from = start + text[start..end].len() - text[start..end].trim_start_matches(';').len();
        if from < end && end > within.start && from < within.end {
            found.extend(
                highlight(&text[from..end], dialect, schema)
                    .into_iter()
                    .map(|(range, kind)| (range.start + from..range.end + from, kind)),
            );
        }
        start = end;
    }
    found
}

pub(crate) fn reading(
    checked: Option<&(String, CompletionContext)>,
    text: &str,
) -> (Vec<usize>, String, Option<String>) {
    match checked {
        Some((checked, context)) => (
            moved(&context.helper_starts, checked, text),
            context.dialect.clone(),
            context.import_style.clone(),
        ),
        None => (Vec::new(), "postgres".to_string(), None),
    }
}
