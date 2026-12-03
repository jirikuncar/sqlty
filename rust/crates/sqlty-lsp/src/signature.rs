use lsp_types::{
    Documentation, MarkupContent, MarkupKind, ParameterInformation, ParameterLabel,
    PositionEncodingKind, SignatureHelp, SignatureHelpParams, SignatureInformation,
};
use sqlty_python::locate;
use sqlty_python::tagged::Tags;

use crate::completion::queries;
use crate::session::Document;
use crate::text::LineIndex;

pub(crate) fn signature_help(
    document: &Document,
    tags: &Tags,
    params: &SignatureHelpParams,
    encoding: &PositionEncodingKind,
) -> Option<SignatureHelp> {
    let (queries, context) = queries(document, tags)?;
    let index = LineIndex::new(&document.text, encoding);
    let offset = index.offset(params.text_document_position_params.position);
    let found = locate::signature_help(
        &queries,
        offset,
        &context.dialect,
        context.schema.as_deref(),
    )?;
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
    Some(SignatureHelp {
        signatures,
        active_signature: Some(count(found.active_signature)),
        active_parameter: Some(count(parameter)),
    })
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
