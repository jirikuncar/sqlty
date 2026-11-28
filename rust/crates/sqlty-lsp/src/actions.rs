//! Diagnostics and code actions in the terms of the protocol.

use std::str::FromStr;

use lsp_types::{
    AnnotatedTextEdit, CodeAction, CodeActionKind, CodeActionOrCommand, CodeActionParams,
    CodeDescription, DiagnosticRelatedInformation, DiagnosticSeverity, DiagnosticTag,
    DocumentChanges, Location, NumberOrString, OneOf, OptionalVersionedTextDocumentIdentifier,
    PositionEncodingKind, TextDocumentEdit, TextEdit, Uri, WorkspaceEdit,
};

use sqlty_sql::diagnostics::Rule;

use crate::text::LineIndex;
use crate::{Diagnostic, Document, Severity};

/// The rules reference; each rule is a heading of it.
const RULES: &str = "https://sqlty.kuncar.dev/reference/rules/";

pub(crate) fn diagnostic(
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
        // Code that can go, which editors fade.
        tags: (Rule::parse(&diagnostic.rule) == Some(Rule::UnusedCte))
            .then(|| vec![DiagnosticTag::UNNECESSARY]),
        ..lsp_types::Diagnostic::default()
    }
}

/// The fix of each diagnostic in the requested range, while the buffer is the one checked.
pub(crate) fn quick_fixes(
    document: Option<&Document>,
    params: &CodeActionParams,
    encoding: &PositionEncodingKind,
) -> Vec<CodeActionOrCommand> {
    let uri = &params.text_document.uri;
    let Some(document) = document else {
        return Vec::new();
    };
    let Some((version, diagnostics)) = &document.diagnostics else {
        return Vec::new();
    };
    if *version != document.version {
        return Vec::new();
    }
    let index = LineIndex::new(&document.text, encoding);
    let (start, end) = (
        index.offset(params.range.start),
        index.offset(params.range.end),
    );
    diagnostics
        .iter()
        .filter(|d| !d.fix.is_empty() && d.start <= end && start <= d.end)
        .map(|d| {
            let edits = d
                .fix
                .iter()
                .map(|edit| {
                    OneOf::Left(TextEdit::new(
                        index.range(edit.start, edit.end),
                        edit.replacement.clone(),
                    ))
                })
                .collect();
            CodeActionOrCommand::CodeAction(CodeAction {
                title: format!("Fix {}", d.rule),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![diagnostic(d, uri, &index)]),
                edit: Some(versioned(uri, *version, edits)),
                is_preferred: Some(true),
                ..CodeAction::default()
            })
        })
        .collect()
}

/// Edits of `uri` that the client drops when the buffer is no longer at `version`.
pub(crate) fn versioned(
    uri: &Uri,
    version: i32,
    edits: Vec<OneOf<TextEdit, AnnotatedTextEdit>>,
) -> WorkspaceEdit {
    WorkspaceEdit {
        document_changes: Some(DocumentChanges::Edits(vec![TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: Some(version),
            },
            edits,
        }])),
        ..WorkspaceEdit::default()
    }
}
