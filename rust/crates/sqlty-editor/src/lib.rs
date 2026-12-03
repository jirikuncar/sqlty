//! The editor features of sqlty as Language Server Protocol answers: diagnostics and their
//! quick fixes, completion, hover, signature help, go to definition and semantic tokens.
//!
//! `sqlty server` sends them as they are; `@sqlty/wasm` answers the same JSON, which its
//! adapter hands to VS Code and Monaco. Engine results carry byte offsets; a [`LineIndex`]
//! turns them into positions in the encoding the client counts in.

#![cfg_attr(coverage_nightly, feature(coverage_attribute), allow(unused_features))]

use std::ops::Range;
use std::str::FromStr;

use lsp_types::{
    AnnotatedTextEdit, CodeAction, CodeActionKind, CodeDescription, DiagnosticRelatedInformation,
    DiagnosticSeverity, DiagnosticTag, DocumentChanges, Documentation, Hover, HoverContents,
    Location, MarkupContent, MarkupKind, NumberOrString, OneOf,
    OptionalVersionedTextDocumentIdentifier, ParameterInformation, ParameterLabel,
    PositionEncodingKind, SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokens,
    SemanticTokensLegend, SignatureHelp, SignatureInformation, TextDocumentEdit, TextEdit, Uri,
    WorkspaceEdit,
};
use serde::Deserialize;
use sqlty_sql::analyzer;
use sqlty_sql::diagnostics::Rule;
use sqlty_sql::highlight::Highlight;

mod completion;
mod text;

pub use completion::{completion, resolve};
pub use text::{diff, LineIndex};

const RULES: &str = "https://sqlty.kuncar.dev/reference/rules/";

/// One diagnostic of a buffer, with byte offsets into its text.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Diagnostic {
    /// The lint rule, as in `# sqlty: ignore[rule]`.
    pub rule: String,
    /// What is wrong.
    pub message: String,
    /// `error` fails `sqlty check`; `warn` does not.
    pub severity: Severity,
    /// The first byte of what the diagnostic is about.
    pub start: usize,
    /// The byte after the last.
    pub end: usize,
    /// The edits of the fix, with the imports they need; empty when none applies.
    #[serde(default)]
    pub fix: Vec<Edit>,
    /// The check it comes from, when that is not `sqlty check`.
    #[serde(default)]
    pub source: Option<String>,
    /// Other places of the buffer it is about, sent as `relatedInformation`.
    #[serde(default)]
    pub related: Vec<Related>,
}

/// A place of the buffer a [`Diagnostic`] points at besides its own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Related {
    /// The first byte.
    pub start: usize,
    /// The byte after the last.
    pub end: usize,
    /// What is there.
    pub message: String,
}

/// How a rule is configured to report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Severity {
    /// `error`: fails `sqlty check`.
    #[serde(rename = "error")]
    Error,
    /// `warn`: printed, does not fail.
    #[serde(rename = "warn")]
    Warning,
}

/// Replace the bytes `start..end` with `replacement`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Edit {
    /// The first byte replaced.
    pub start: usize,
    /// The byte after the last replaced.
    pub end: usize,
    /// The new text.
    pub replacement: String,
}

impl From<sqlty_python::checker::Diagnostic> for Diagnostic {
    fn from(found: sqlty_python::checker::Diagnostic) -> Self {
        Self {
            rule: found.rule.name().to_string(),
            message: found.message,
            severity: found.severity.into(),
            start: found.span.start,
            end: found.span.end,
            fix: found
                .fix
                .into_iter()
                .map(|edit| Edit {
                    start: edit.range.start,
                    end: edit.range.end,
                    replacement: edit.replacement,
                })
                .collect(),
            source: None,
            related: found
                .related
                .into_iter()
                .map(|related| Related {
                    start: related.span.start,
                    end: related.span.end,
                    message: related.message,
                })
                .collect(),
        }
    }
}

impl From<sqlty_python::rules::Severity> for Severity {
    fn from(severity: sqlty_python::rules::Severity) -> Self {
        match severity {
            sqlty_python::rules::Severity::Error => Self::Error,
            _ => Self::Warning,
        }
    }
}

/// `diagnostic` of the buffer `uri`, linked to its rule's page.
pub fn diagnostic(
    diagnostic: &Diagnostic,
    uri: &Uri,
    index: &LineIndex<'_>,
) -> lsp_types::Diagnostic {
    lsp_types::Diagnostic {
        range: index.range(diagnostic.start, diagnostic.end),
        severity: Some(match diagnostic.severity {
            Severity::Error => DiagnosticSeverity::ERROR,
            Severity::Warning => DiagnosticSeverity::WARNING,
        }),
        code: Some(NumberOrString::String(diagnostic.rule.clone())),
        code_description: Uri::from_str(&format!("{RULES}{}/", diagnostic.rule))
            .ok()
            .map(|href| CodeDescription { href }),
        source: Some(
            diagnostic
                .source
                .clone()
                .unwrap_or_else(|| "sqlty".to_string()),
        ),
        message: diagnostic.message.clone(),
        related_information: (!diagnostic.related.is_empty()).then(|| {
            diagnostic
                .related
                .iter()
                .map(|related| DiagnosticRelatedInformation {
                    location: Location::new(uri.clone(), index.range(related.start, related.end)),
                    message: related.message.clone(),
                })
                .collect()
        }),
        tags: (Rule::parse(&diagnostic.rule) == Some(Rule::UnusedCte))
            .then(|| vec![DiagnosticTag::UNNECESSARY]),
        ..lsp_types::Diagnostic::default()
    }
}

/// The quick fix of `found`, applying its edits to the buffer `uri` at `version`; `None`
/// when it has none.
pub fn quick_fix(
    found: &Diagnostic,
    uri: &Uri,
    version: Option<i32>,
    index: &LineIndex<'_>,
) -> Option<CodeAction> {
    if found.fix.is_empty() {
        return None;
    }
    let edits = found
        .fix
        .iter()
        .map(|edit| {
            OneOf::Left(TextEdit::new(
                index.range(edit.start, edit.end),
                edit.replacement.clone(),
            ))
        })
        .collect();
    Some(CodeAction {
        title: format!("Fix {}", found.rule),
        kind: Some(CodeActionKind::QUICKFIX),
        diagnostics: Some(vec![diagnostic(found, uri, index)]),
        edit: Some(versioned(uri, version, edits)),
        is_preferred: Some(true),
        ..CodeAction::default()
    })
}

/// `edits` of the buffer `uri` at `version`.
pub fn versioned(
    uri: &Uri,
    version: Option<i32>,
    edits: Vec<OneOf<TextEdit, AnnotatedTextEdit>>,
) -> WorkspaceEdit {
    WorkspaceEdit {
        document_changes: Some(DocumentChanges::Edits(vec![TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version,
            },
            edits,
        }])),
        ..WorkspaceEdit::default()
    }
}

/// What the word of [`analyzer::hover`] is, in Markdown.
pub fn hover(found: analyzer::Hover, index: &LineIndex<'_>) -> Hover {
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: found.contents,
        }),
        range: Some(index.range(found.range.start, found.range.end)),
    }
}

/// The overloads of [`analyzer::signature_help`], each linked to its documentation. Past
/// the last parameter, the active one is the count of parameters, which clients highlight
/// none for.
pub fn signature_help(found: &analyzer::SignatureHelp) -> SignatureHelp {
    let signatures = found
        .signatures
        .iter()
        .map(|signature| SignatureInformation {
            label: signature.label.to_string(),
            documentation: Some(Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                value: format!("[Documentation]({})", signature.url()),
            })),
            parameters: Some(
                signature
                    .parameters
                    .iter()
                    .map(|parameter| ParameterInformation {
                        label: ParameterLabel::LabelOffsets([
                            count(parameter.label.0),
                            count(parameter.label.1),
                        ]),
                        documentation: None,
                    })
                    .collect(),
            ),
            active_parameter: None,
        })
        .collect();
    let active = &found.signatures[found.active_signature];
    let parameter = found.active_parameter.unwrap_or(active.parameters.len());
    SignatureHelp {
        signatures,
        active_signature: Some(count(found.active_signature)),
        active_parameter: Some(count(parameter)),
    }
}

/// Where [`analyzer::definition`] points: in the buffer `uri`, or in the schema `sql`
/// that the `files` were read into, each with the byte it starts at.
#[expect(clippy::too_many_arguments, reason = "split it, never grow it")]
pub fn location<F>(
    found: analyzer::Definition,
    uri: &Uri,
    index: &LineIndex<'_>,
    schema: Option<(&str, &[(F, usize)])>,
    file: impl Fn(&F) -> Option<Uri>,
    encoding: &PositionEncodingKind,
) -> Option<Location> {
    let range = match found {
        analyzer::Definition::Query(range) => {
            return Some(Location::new(
                uri.clone(),
                index.range(range.start, range.end),
            ))
        }
        analyzer::Definition::Schema(range) => range,
    };
    let (sql, files) = schema?;
    let at = files
        .partition_point(|(_, start)| *start <= range.start)
        .checked_sub(1)?;
    let (name, start) = &files[at];
    let end = files.get(at + 1).map_or(sql.len(), |(_, next)| next - 1);
    let text = sql.get(*start..end)?;
    let (from, to) = (range.start - start, (range.end - start).min(text.len()));
    let first = text[..from].rfind('\n').map_or(0, |at| at + 1);
    let last = text[to..].find('\n').map_or(text.len(), |at| to + at);
    let lines = count(text[..first].matches('\n').count());
    let mut range = LineIndex::new(&text[first..last], encoding).range(from - first, to - first);
    range.start.line += lines;
    range.end.line += lines;
    Some(Location::new(file(name)?, range))
}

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

/// The token types and modifiers [`tokens`] counts in.
pub fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: TYPES.map(SemanticTokenType::new).to_vec(),
        token_modifiers: MODIFIERS.map(SemanticTokenModifier::new).to_vec(),
    }
}

/// The highlights `found` in `index`'s text as semantic tokens, one per line a highlight
/// spans.
pub fn tokens(
    found: impl IntoIterator<Item = (Range<usize>, Highlight)>,
    index: &LineIndex<'_>,
) -> SemanticTokens {
    let text = index.text();
    let mut data = Vec::new();
    let mut previous = lsp_types::Position::new(0, 0);
    for (range, kind) in found {
        let mut start = range.start;
        for line in text[range].split_inclusive(['\n', '\r']) {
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

fn position(names: &[&str], name: &str) -> u32 {
    names
        .iter()
        .position(|known| *known == name)
        .and_then(|at| u32::try_from(at).ok())
        .unwrap_or_default()
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
