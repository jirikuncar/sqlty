use std::collections::BTreeSet;

use lsp_types::{
    CodeActionOrCommand, CodeActionParams, CompletionParams, GotoDefinitionParams,
    GotoDefinitionResponse, Hover, HoverParams, PositionEncodingKind, SignatureHelp,
    SignatureHelpParams, TextDocumentPositionParams,
};
use serde_json::Value;
use sqlty_python::locate::{self, Queries};
use sqlty_python::queries;
use sqlty_python::rewriter::ImportStyle;
use sqlty_python::suppress::IgnoreLines;
use sqlty_python::tagged::Tags;

use crate::editor::{self, LineIndex};
use crate::model::CompletionContext;
use crate::session::Document;

const LIMIT: usize = 200;

struct At<'a> {
    document: &'a Document,
    tags: &'a Tags,
    context: &'a CompletionContext,
    index: LineIndex<'a>,
    offset: usize,
    style: Option<ImportStyle>,
    starts: Vec<usize>,
}

impl<'a> At<'a> {
    fn new(
        document: &'a Document,
        tags: &'a Tags,
        position: &TextDocumentPositionParams,
        encoding: &PositionEncodingKind,
    ) -> Option<Self> {
        let (checked, context) = document.completion.as_ref()?;
        let index = LineIndex::new(&document.text, encoding);
        Some(Self {
            document,
            tags,
            context,
            offset: index.offset(position.position),
            index,
            style: ImportStyle::parse(context.import_style.as_deref()).ok(),
            starts: moved(&context.helper_starts, checked, &document.text),
        })
    }

    fn queries(&self) -> Option<Queries<'_>> {
        if !self.document.python() {
            return Some(Queries::tagged(
                self.index.text(),
                self.tags,
                &self.context.dialect,
            ));
        }
        Some(Queries::new(
            self.index.text(),
            self.style.as_ref()?,
            &self.starts,
        ))
    }
}

pub(crate) fn complete(
    document: &Document,
    tags: &Tags,
    params: &CompletionParams,
    encoding: &PositionEncodingKind,
    edit_range: bool,
) -> Option<Value> {
    let at = At::new(document, tags, &params.text_document_position, encoding)?;
    let (context, schema) = (at.context, at.context.schema.as_deref());
    let found = locate::complete(&at.queries()?, at.offset, &context.dialect, schema, LIMIT)?;
    Some(editor::completion(found, &at.index, edit_range))
}

pub(crate) fn hover(
    document: &Document,
    tags: &Tags,
    params: &HoverParams,
    encoding: &PositionEncodingKind,
) -> Option<Hover> {
    let at = At::new(
        document,
        tags,
        &params.text_document_position_params,
        encoding,
    )?;
    let (context, schema) = (at.context, at.context.schema.as_deref());
    let found = locate::hover(&at.queries()?, at.offset, &context.dialect, schema)?;
    Some(editor::hover(found, &at.index))
}

pub(crate) fn signature_help(
    document: &Document,
    tags: &Tags,
    params: &SignatureHelpParams,
    encoding: &PositionEncodingKind,
) -> Option<SignatureHelp> {
    let at = At::new(
        document,
        tags,
        &params.text_document_position_params,
        encoding,
    )?;
    let (context, schema) = (at.context, at.context.schema.as_deref());
    let found = locate::signature_help(&at.queries()?, at.offset, &context.dialect, schema)?;
    Some(editor::signature_help(&found))
}

pub(crate) fn definition(
    document: &Document,
    tags: &Tags,
    params: &GotoDefinitionParams,
    encoding: &PositionEncodingKind,
) -> Option<GotoDefinitionResponse> {
    let position = &params.text_document_position_params;
    let at = At::new(document, tags, position, encoding)?;
    let context = at.context;
    let schema = context.schema.as_deref();
    let schema_sql = context.schema_sql.as_deref();
    let found = match context.query_format {
        Some(format) => queries::definition(
            at.index.text(),
            format,
            at.offset,
            &context.dialect,
            schema,
            schema_sql,
        ),
        None => locate::definition(
            &at.queries()?,
            at.offset,
            &context.dialect,
            schema,
            schema_sql,
        ),
    }?;
    editor::location(
        found,
        &position.text_document.uri,
        &at.index,
        schema_sql.map(|sql| (sql, context.schema_files.as_slice())),
        crate::uri::from_path,
        encoding,
    )
    .map(GotoDefinitionResponse::Scalar)
}

pub(crate) fn quick_fixes(
    document: Option<&Document>,
    params: &CodeActionParams,
    encoding: &PositionEncodingKind,
) -> Vec<CodeActionOrCommand> {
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
    let found: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.start <= end && start <= d.end)
        .collect();
    if found.is_empty() {
        return Vec::new();
    }
    let (uri, version) = (&params.text_document.uri, Some(*version));
    let sql = uri.path().as_str().ends_with(".sql");
    let lines = IgnoreLines::new(&document.text, sql);
    let mut ignored = BTreeSet::new();
    found
        .into_iter()
        .flat_map(|d| {
            let fix = editor::quick_fix(d, uri, version, &index);
            let ignore = (ignored.insert((d.line, &d.rule)))
                .then(|| editor::ignore_fix(d, uri, version, &index, &lines))
                .flatten();
            fix.into_iter().chain(ignore)
        })
        .map(CodeActionOrCommand::CodeAction)
        .collect()
}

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
