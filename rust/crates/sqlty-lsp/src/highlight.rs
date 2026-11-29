//! `textDocument/semanticTokens/full` and `/range`: the SQL tokens of the strings `sqlty
//! check` reads, or of a `.sql` file's statements, answered on the protocol thread from the
//! buffer's text and its last check. A range request reads only the queries it overlaps.
//!
//! Before the first check, or in a file without helper calls, the marked and wrapped
//! strings are found from the text alone. A check that finds other helper strings asks the
//! client to request the tokens again (`workspace/semanticTokens/refresh`).

use lsp_types::{
    PositionEncodingKind, SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokens,
    SemanticTokensLegend,
};
use std::ops::Range;

use sqlty_python::locate::Queries;
use sqlty_python::rewriter::ImportStyle;
use sqlty_sql::analyzer::{statement_ranges, SchemaData};
use sqlty_sql::highlight::{highlight, Highlight};

use crate::completion::moved;
use crate::text::LineIndex;
use crate::{CompletionContext, Document};

/// The token types and modifiers [`Highlight`] names, in legend order: indices already
/// sent never change.
const TYPES: [&str; 14] = [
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
    "enumMember",
];
const MODIFIERS: [&str; 3] = ["declaration", "defaultLibrary", "deprecated"];

pub(crate) fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: TYPES.map(SemanticTokenType::new).to_vec(),
        token_modifiers: MODIFIERS.map(SemanticTokenModifier::new).to_vec(),
    }
}

/// The tokens of `document` that overlap `within` (all of them for `None`), one per line of
/// each colored range: of its checked strings for a Python buffer, of its statements for a
/// `.sql` one the project's `queries` name (others have no dialect to lex them by).
pub(crate) fn tokens(
    document: &Document,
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
    let found = if document.python {
        let Ok(style) = ImportStyle::parse(style.as_deref()) else {
            return SemanticTokens::default();
        };
        Queries::new(text, &style, &starts).highlights_within(&dialect, schema, within)
    } else if document.completion.is_some() {
        statements(text, &dialect, schema, within)
    } else {
        return SemanticTokens::default();
    };
    let mut data = Vec::new();
    let mut previous = lsp_types::Position::new(0, 0);
    for (range, kind) in found {
        let mut start = range.start;
        for line in text[range].split_inclusive('\n') {
            let end = start + line.trim_end_matches(['\n', '\r']).len();
            let (from, to) = (index.position(start), index.position(end));
            start += line.len();
            if from == to {
                continue;
            }
            let delta_line = from.line - previous.line;
            data.push(SemanticToken {
                delta_line,
                delta_start: if delta_line == 0 {
                    from.character - previous.character
                } else {
                    from.character
                },
                length: to.character - from.character,
                token_type: position(&TYPES, kind.token_type()),
                token_modifiers_bitset: kind.modifiers().iter().fold(0, |bits, modifier| {
                    bits | 1 << position(&MODIFIERS, modifier)
                }),
            });
            previous = from;
        }
    }
    SemanticTokens {
        result_id: None,
        data,
    }
}

/// What to color in the statements of a `.sql` file that overlap `within`, each with the
/// comments before it.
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

/// What highlighting reads of `text` from its last check: the helper strings, moved with
/// the edits since, the dialect and the import style. Before the first check: none,
/// PostgreSQL and the default.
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

fn position(names: &[&str], name: &str) -> u32 {
    names
        .iter()
        .position(|known| *known == name)
        .and_then(|at| u32::try_from(at).ok())
        .unwrap_or_default()
}
