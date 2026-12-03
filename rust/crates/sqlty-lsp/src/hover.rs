use lsp_types::{
    Hover, HoverContents, HoverParams, MarkupContent, MarkupKind, PositionEncodingKind,
};
use sqlty_python::locate;
use sqlty_python::tagged::Tags;

use crate::completion::queries;
use crate::session::Document;
use crate::text::LineIndex;

pub(crate) fn hover(
    document: &Document,
    tags: &Tags,
    params: &HoverParams,
    encoding: &PositionEncodingKind,
) -> Option<Hover> {
    let (queries, context) = queries(document, tags)?;
    let index = LineIndex::new(&document.text, encoding);
    let offset = index.offset(params.text_document_position_params.position);
    let found = locate::hover(
        &queries,
        offset,
        &context.dialect,
        context.schema.as_deref(),
    )?;
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: found.contents,
        }),
        range: Some(index.range(found.range.start, found.range.end)),
    })
}
