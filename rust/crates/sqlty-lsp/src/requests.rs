use std::sync::mpsc;

use lsp_server::{ErrorCode, Request, Response};
use lsp_types::request::{
    CodeActionRequest, Completion, GotoDefinition, HoverRequest, Request as _,
    ResolveCompletionItem, SemanticTokensFullRequest, SemanticTokensRangeRequest,
    SignatureHelpRequest,
};
use lsp_types::{
    CodeActionKind, CodeActionParams, CompletionItem, CompletionParams, GotoDefinitionParams,
    HoverParams, SemanticTokensParams, SemanticTokensRangeParams, SignatureHelpParams, Uri,
};

use crate::session::{Job, Shared};
use crate::{editor, features, highlight};

/// The code action kind of `sqlty check --fix`, run by `editor.codeActionsOnSave`.
pub const FIX_ALL: &str = "source.fixAll.sqlty";

/// The code action kind of `sqlty format`. Not `textDocument/formatting`, which would
/// take the place of the Python formatter.
pub const FORMAT: &str = "source.format.sqlty";

/// The request for the semantic tokens of any buffer the server reads, with the version they
/// were computed for, so an editor can paint them without registering a token provider.
pub const TOKENS: &str = "sqlty/tokens";

/// The code action kind of `sqlty rewrite`.
pub const REWRITE: &str = "source.rewrite.sqlty";

/// The code action kind of `sqlty strip`.
pub const STRIP: &str = "source.strip.sqlty";

impl Shared {
    pub(crate) fn request(&self, request: Request, jobs: &mpsc::Sender<Job>) {
        if request.method == CodeActionRequest::METHOD {
            return self.code_action(request, jobs);
        }
        let uri = request
            .params
            .pointer("/textDocument/uri")
            .and_then(|uri| serde_json::from_value::<Uri>(uri.clone()).ok());
        let mut documents = self.documents();
        let waiting = uri
            .and_then(|uri| documents.get_mut(&uri))
            .and_then(|document| document.waiting.as_mut());
        match waiting {
            Some(waiting) => waiting.push(request),
            None => {
                drop(documents);
                self.read(request);
            }
        }
    }

    pub(crate) fn read(&self, request: Request) {
        match request.method.as_str() {
            Completion::METHOD => {
                let Ok(params) = serde_json::from_value::<CompletionParams>(request.params) else {
                    return self.invalid(request.id, "completion");
                };
                let found = self
                    .documents()
                    .get(&params.text_document_position.text_document.uri)
                    .filter(|document| self.completion && !document.sql())
                    .and_then(|document| {
                        features::complete(
                            document,
                            &self.tags,
                            &params,
                            &self.encoding,
                            self.edit_range,
                        )
                    });
                self.send(Response {
                    id: request.id,
                    response_result: Ok(found.unwrap_or_default()),
                });
            }
            GotoDefinition::METHOD => {
                let Ok(params) = serde_json::from_value::<GotoDefinitionParams>(request.params)
                else {
                    return self.invalid(request.id, "definition");
                };
                let found = self
                    .documents()
                    .get(&params.text_document_position_params.text_document.uri)
                    .filter(|_| self.definition)
                    .and_then(|document| {
                        features::definition(document, &self.tags, &params, &self.encoding)
                    });
                self.send(Response::new_ok(request.id, found));
            }
            HoverRequest::METHOD => {
                let Ok(params) = serde_json::from_value::<HoverParams>(request.params) else {
                    return self.invalid(request.id, "hover");
                };
                let found = self
                    .documents()
                    .get(&params.text_document_position_params.text_document.uri)
                    .filter(|document| self.hover && !document.sql())
                    .and_then(|document| {
                        features::hover(document, &self.tags, &params, &self.encoding)
                    });
                self.send(Response::new_ok(request.id, found));
            }
            SignatureHelpRequest::METHOD => {
                let Ok(params) = serde_json::from_value::<SignatureHelpParams>(request.params)
                else {
                    return self.invalid(request.id, "signature help");
                };
                let found = self
                    .documents()
                    .get(&params.text_document_position_params.text_document.uri)
                    .filter(|document| self.signature_help && !document.sql())
                    .and_then(|document| {
                        features::signature_help(document, &self.tags, &params, &self.encoding)
                    });
                self.send(Response::new_ok(request.id, found));
            }
            SemanticTokensFullRequest::METHOD => {
                let Ok(params) = serde_json::from_value::<SemanticTokensParams>(request.params)
                else {
                    return self.invalid(request.id, "semantic tokens");
                };
                let found = self
                    .documents()
                    .get(&params.text_document.uri)
                    .filter(|document| self.highlights(document))
                    .map(|document| highlight::tokens(document, &self.tags, &self.encoding, None));
                self.send(Response::new_ok(request.id, found));
            }
            SemanticTokensRangeRequest::METHOD => {
                let Ok(params) =
                    serde_json::from_value::<SemanticTokensRangeParams>(request.params)
                else {
                    return self.invalid(request.id, "semantic tokens");
                };
                let found = self
                    .documents()
                    .get(&params.text_document.uri)
                    .filter(|document| self.highlights(document))
                    .map(|document| {
                        highlight::tokens(document, &self.tags, &self.encoding, Some(params.range))
                    });
                self.send(Response::new_ok(request.id, found));
            }
            TOKENS => {
                let Ok(params) = serde_json::from_value::<SemanticTokensParams>(request.params)
                else {
                    return self.invalid(request.id, "tokens");
                };
                let found = self
                    .documents()
                    .get(&params.text_document.uri)
                    .filter(|_| self.highlighting.highlighting)
                    .map(|document| {
                        let tokens = highlight::tokens(document, &self.tags, &self.encoding, None);
                        let mut answer = serde_json::to_value(tokens).unwrap_or_default();
                        answer["version"] = document.version.into();
                        answer
                    });
                self.send(Response::new_ok(request.id, found));
            }
            ResolveCompletionItem::METHOD => {
                let Ok(item) = serde_json::from_value::<CompletionItem>(request.params) else {
                    return self.invalid(request.id, "completion item");
                };
                self.send(Response::new_ok(request.id, editor::resolve(item)));
            }
            _ => self.send(Response::new_err(
                request.id,
                ErrorCode::MethodNotFound as i32,
                format!("sqlty does not handle {}", request.method),
            )),
        }
    }

    fn invalid(&self, id: lsp_server::RequestId, what: &str) {
        self.send(Response::new_err(
            id,
            ErrorCode::InvalidParams as i32,
            format!("invalid {what} parameters"),
        ));
    }

    fn code_action(&self, request: Request, jobs: &mpsc::Sender<Job>) {
        let Ok(params) = serde_json::from_value::<CodeActionParams>(request.params) else {
            return self.invalid(request.id, "code action");
        };
        let wants = |kind: &str| {
            params.context.only.as_ref().is_none_or(|only| {
                only.iter().any(|asked| {
                    kind == asked.as_str() || kind.starts_with(&format!("{}.", asked.as_str()))
                })
            })
        };
        let kinds: Vec<_> = [FIX_ALL, FORMAT, REWRITE, STRIP]
            .into_iter()
            .filter(|kind| wants(kind))
            .collect();
        if params.context.only.is_some() && !kinds.is_empty() {
            let _ = jobs.send(Job::Source(request.id, params.text_document.uri, kinds));
            return;
        }
        let actions = if wants(CodeActionKind::QUICKFIX.as_str()) {
            let documents = self.documents();
            features::quick_fixes(
                documents.get(&params.text_document.uri),
                &params,
                &self.encoding,
            )
        } else {
            Vec::new()
        };
        self.send(Response::new_ok(request.id, actions));
    }
}
