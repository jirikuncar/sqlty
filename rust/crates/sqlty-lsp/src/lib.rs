//! The language server of `sqlty server`: diagnostics, quick fixes, fix-all, completion,
//! hover, signature help, go to definition and SQL highlighting for Python files, the
//! diagnostics, go to definition and highlighting of `.sql` query files, and completion,
//! hover, signature help, go to definition and highlighting in the tagged templates of
//! TypeScript and JavaScript files.
//!
//! The protocol runs on the thread that calls [`run`]. Checks run on one worker thread that
//! owns a [`Workspace`] per project root. The worker checks the newest text of each buffer
//! and publishes the result only while that text is current. Completion is answered on the
//! protocol thread from what the buffer's last check left (see [`CompletionContext`]), never
//! behind a check; so are hover, signature help and semantic tokens. Only a request before
//! the buffer's first check waits for it, as the worker loads the project.

#![cfg_attr(coverage_nightly, feature(coverage_attribute), allow(unused_features))]

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument, DidOpenTextDocument,
    DidSaveTextDocument, Notification as _,
};
use lsp_types::request::{
    CodeActionRequest, Completion, GotoDefinition, HoverRequest, Request as _,
    ResolveCompletionItem, SemanticTokensFullRequest, SemanticTokensRangeRequest,
    SignatureHelpRequest,
};
use lsp_types::{
    CodeActionKind, CodeActionOptions, CodeActionParams, CodeActionProviderCapability,
    CompletionItem, CompletionOptions, CompletionParams, DocumentFilter, GotoDefinitionParams,
    HoverParams, HoverProviderCapability, InitializeParams, OneOf, PositionEncodingKind,
    SemanticTokensFullOptions, SemanticTokensOptions, SemanticTokensParams,
    SemanticTokensRangeParams, SemanticTokensRegistrationOptions, SemanticTokensServerCapabilities,
    ServerCapabilities, ServerInfo, SignatureHelpOptions, SignatureHelpParams,
    StaticRegistrationOptions, TextDocumentRegistrationOptions, TextDocumentSyncCapability,
    TextDocumentSyncKind, TextDocumentSyncOptions, TextDocumentSyncSaveOptions, Uri,
};

pub mod editor;
mod features;
mod highlight;
mod model;
mod session;
mod uri;
mod worker;

pub use model::{CompletionContext, Diagnostic, Edit, Related, Severity, Workspace};
pub use session::Settings;
use session::{Document, Job, Shared, SCRIPTS};

/// The code action kind of `sqlty check --fix`, run by `editor.codeActionsOnSave`.
pub const FIX_ALL: &str = "source.fixAll.sqlty";

/// The code action kind of `sqlty format`. Not `textDocument/formatting`, which would
/// take the place of the Python formatter.
pub const FORMAT: &str = "source.format.sqlty";

/// The code action kind of `sqlty rewrite`.
pub const REWRITE: &str = "source.rewrite.sqlty";

/// The code action kind of `sqlty strip`.
pub const STRIP: &str = "source.strip.sqlty";

/// Serve on standard input and output, as `sqlty server` does.
pub fn stdio<W, F>(open: F) -> Result<(), Box<dyn Error + Send + Sync>>
where
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String> + Send + 'static,
{
    let (connection, io) = Connection::stdio();
    run(&connection, open)?;
    drop(connection);
    io.join()?;
    Ok(())
}

/// How long [`run`] waits at exit for a check still running before it returns anyway.
pub const EXIT_GRACE: Duration = Duration::from_secs(1);

/// Serve `connection` until the client shuts it down. `open` loads the workspace of a
/// project root with the client's settings; its error is shown to the user, and the
/// root's files go unchecked.
pub fn run<W, F>(connection: &Connection, open: F) -> Result<(), Box<dyn Error + Send + Sync>>
where
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String> + Send + 'static,
{
    let (id, params) = connection.initialize_start()?;
    let params: InitializeParams = serde_json::from_value(params)?;
    let encoding = encoding(&params);
    let settings = Settings::new(params.initialization_options.as_ref());
    let result = lsp_types::InitializeResult {
        capabilities: capabilities(encoding.clone(), &settings),
        server_info: Some(ServerInfo {
            name: "sqlty".to_string(),
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
        }),
    };
    connection
        .sender
        .send(Response::new_ok(id, result).into())?;
    let shared = Shared {
        documents: Arc::default(),
        background: Arc::default(),
        sender: Arc::new(RwLock::new(Some(connection.sender.clone()))),
        encoding,
        refresh: settings.highlighting && refresh_support(&params),
        requests: Arc::default(),
        completion: settings.completion,
        edit_range: edit_range_support(&params),
        hover: settings.hover,
        signature_help: settings.signature_help,
        definition: settings.definition,
        highlighting: Arc::new(settings.clone()),
        tags: Arc::new(sqlty_python::tagged::Tags::new(&settings.tags)),
    };
    let (jobs, queue) = mpsc::channel();
    let (finished, done) = mpsc::channel::<()>();
    let worker = {
        let shared = shared.clone();
        let roots = roots(&params);
        std::thread::spawn(move || {
            let _finished = finished;
            worker::work(&queue, &shared, &roots, &settings, open);
        })
    };
    for message in &connection.receiver {
        match message {
            Message::Request(request) => {
                if connection.handle_shutdown(&request)? {
                    break;
                }
                shared.request(request, &jobs);
            }
            Message::Notification(notification) => shared.notify(notification, &jobs),
            Message::Response(_) => {}
        }
    }
    shared.close();
    drop(jobs);
    if done.recv_timeout(EXIT_GRACE) != Err(RecvTimeoutError::Timeout) {
        worker.join().map_err(|_| "the check worker panicked")?;
    }
    Ok(())
}

impl Shared {
    fn notify(&self, notification: Notification, jobs: &mpsc::Sender<Job>) {
        let params = notification.params;
        match notification.method.as_str() {
            DidOpenTextDocument::METHOD => {
                let Ok(params) =
                    serde_json::from_value::<lsp_types::DidOpenTextDocumentParams>(params)
                else {
                    return;
                };
                let document = params.text_document;
                let language = document.language_id.as_str();
                if !matches!(language, "python" | "sql") && !SCRIPTS.contains(&language) {
                    return;
                }
                self.documents().insert(
                    document.uri.clone(),
                    Document {
                        language: document.language_id,
                        text: document.text,
                        version: document.version,
                        diagnostics: None,
                        completion: None,
                        waiting: Some(Vec::new()),
                    },
                );
                let _ = jobs.send(Job::Check(document.uri));
            }
            DidChangeTextDocument::METHOD => {
                let Ok(params) =
                    serde_json::from_value::<lsp_types::DidChangeTextDocumentParams>(params)
                else {
                    return;
                };
                let uri = params.text_document.uri;
                let Some(change) = params.content_changes.into_iter().last() else {
                    return;
                };
                if let Some(document) = self.documents().get_mut(&uri) {
                    document.text = change.text;
                    document.version = params.text_document.version;
                    let _ = jobs.send(Job::Check(uri));
                }
            }
            DidCloseTextDocument::METHOD => {
                let Ok(params) =
                    serde_json::from_value::<lsp_types::DidCloseTextDocumentParams>(params)
                else {
                    return;
                };
                let uri = params.text_document.uri;
                let removed = self.documents().remove(&uri);
                if let Some(document) = removed {
                    for request in document.waiting.into_iter().flatten() {
                        self.read(request);
                    }
                    let background = self.background().get(&uri).cloned();
                    self.publish(uri, background.unwrap_or_default(), None);
                }
            }
            DidSaveTextDocument::METHOD => {
                let Ok(params) =
                    serde_json::from_value::<lsp_types::DidSaveTextDocumentParams>(params)
                else {
                    return;
                };
                if is_config(&params.text_document.uri) {
                    self.reload(jobs);
                }
            }
            DidChangeWatchedFiles::METHOD => {
                let Ok(params) =
                    serde_json::from_value::<lsp_types::DidChangeWatchedFilesParams>(params)
                else {
                    return;
                };
                if params.changes.iter().any(|change| is_config(&change.uri)) {
                    self.reload(jobs);
                }
            }
            _ => {}
        }
    }

    fn reload(&self, jobs: &mpsc::Sender<Job>) {
        let _ = jobs.send(Job::Reload);
        for uri in self.documents().keys() {
            let _ = jobs.send(Job::Check(uri.clone()));
        }
    }

    fn request(&self, request: Request, jobs: &mpsc::Sender<Job>) {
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

    #[expect(clippy::too_many_lines, reason = "split it, never grow it")]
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

fn encoding(params: &InitializeParams) -> PositionEncodingKind {
    let offered = params
        .capabilities
        .general
        .as_ref()
        .and_then(|general| general.position_encodings.as_ref());
    if offered.is_some_and(|kinds| kinds.contains(&PositionEncodingKind::UTF8)) {
        PositionEncodingKind::UTF8
    } else {
        PositionEncodingKind::UTF16
    }
}

fn capabilities(encoding: PositionEncodingKind, settings: &Settings) -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(encoding),
        text_document_sync: Some(TextDocumentSyncCapability::Options(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::FULL),
                save: Some(TextDocumentSyncSaveOptions::Supported(true)),
                ..TextDocumentSyncOptions::default()
            },
        )),
        code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
            code_action_kinds: Some(vec![
                CodeActionKind::QUICKFIX,
                CodeActionKind::from(FIX_ALL),
                CodeActionKind::from(FORMAT),
                CodeActionKind::from(REWRITE),
                CodeActionKind::from(STRIP),
            ]),
            ..CodeActionOptions::default()
        })),
        semantic_tokens_provider: settings.highlighting.then(|| {
            let options = SemanticTokensOptions {
                legend: editor::legend(),
                full: Some(SemanticTokensFullOptions::Bool(true)),
                range: Some(true),
                ..SemanticTokensOptions::default()
            };
            let Some(languages) = &settings.highlighted else {
                return SemanticTokensServerCapabilities::SemanticTokensOptions(options);
            };
            let filters = languages.iter().map(|language| DocumentFilter {
                language: Some(language.clone()),
                scheme: Some("file".to_string()),
                pattern: None,
            });
            SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(
                SemanticTokensRegistrationOptions {
                    text_document_registration_options: TextDocumentRegistrationOptions {
                        document_selector: Some(filters.collect()),
                    },
                    semantic_tokens_options: options,
                    static_registration_options: StaticRegistrationOptions::default(),
                },
            )
        }),
        completion_provider: settings.completion.then(|| CompletionOptions {
            trigger_characters: Some(vec![".".to_string()]),
            resolve_provider: Some(true),
            ..CompletionOptions::default()
        }),
        hover_provider: settings
            .hover
            .then_some(HoverProviderCapability::Simple(true)),
        signature_help_provider: settings.signature_help.then(|| SignatureHelpOptions {
            trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
            retrigger_characters: Some(vec![",".to_string()]),
            ..SignatureHelpOptions::default()
        }),
        definition_provider: settings.definition.then_some(OneOf::Left(true)),
        ..ServerCapabilities::default()
    }
}

fn refresh_support(params: &InitializeParams) -> bool {
    params
        .capabilities
        .workspace
        .as_ref()
        .and_then(|workspace| workspace.semantic_tokens.as_ref())
        .and_then(|tokens| tokens.refresh_support)
        .unwrap_or(false)
}

fn edit_range_support(params: &InitializeParams) -> bool {
    params
        .capabilities
        .text_document
        .as_ref()
        .and_then(|document| document.completion.as_ref())
        .and_then(|completion| completion.completion_list.as_ref())
        .and_then(|list| list.item_defaults.as_ref())
        .is_some_and(|defaults| defaults.iter().any(|name| name == "editRange"))
}

#[allow(deprecated)]
fn roots(params: &InitializeParams) -> Vec<PathBuf> {
    let folders = params
        .workspace_folders
        .iter()
        .flatten()
        .map(|folder| &folder.uri);
    folders
        .chain(params.root_uri.as_ref())
        .filter_map(uri::to_path)
        .collect()
}

fn is_config(uri: &Uri) -> bool {
    let path = uri.path().as_str();
    ["/pyproject.toml", "/sqlty.toml", "/Cargo.toml", ".sql"]
        .iter()
        .any(|suffix| path.ends_with(suffix))
}
