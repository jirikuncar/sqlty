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
//! behind a check; so are hover, signature help and semantic tokens.

#![cfg_attr(coverage_nightly, feature(coverage_attribute), allow(unused_features))]

use std::collections::HashMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use crossbeam_channel::Sender;
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument, DidOpenTextDocument,
    DidSaveTextDocument, LogMessage, Notification as _, PublishDiagnostics, ShowMessage,
};
use lsp_types::request::{
    CodeActionRequest, Completion, GotoDefinition, HoverRequest, Request as _,
    ResolveCompletionItem, SemanticTokensFullRequest, SemanticTokensRangeRequest,
    SemanticTokensRefresh, SignatureHelpRequest,
};
use lsp_types::{
    CodeActionKind, CodeActionOptions, CodeActionParams, CodeActionProviderCapability,
    CompletionItem, CompletionOptions, CompletionParams, DocumentFilter, GotoDefinitionParams,
    HoverParams, HoverProviderCapability, InitializeParams, LogMessageParams, MessageType, OneOf,
    PositionEncodingKind, PublishDiagnosticsParams, SemanticTokensFullOptions,
    SemanticTokensOptions, SemanticTokensParams, SemanticTokensRangeParams,
    SemanticTokensRegistrationOptions, SemanticTokensServerCapabilities, ServerCapabilities,
    ServerInfo, ShowMessageParams, SignatureHelpOptions, SignatureHelpParams,
    StaticRegistrationOptions, TextDocumentRegistrationOptions, TextDocumentSyncCapability,
    TextDocumentSyncKind, TextDocumentSyncOptions, TextDocumentSyncSaveOptions, Uri,
};

mod actions;
mod completion;
mod definition;
mod highlight;
mod hover;
mod signature;
mod text;
mod uri;
mod worker;

/// The code action kind of `sqlty check --fix`, run by `editor.codeActionsOnSave`.
pub const FIX_ALL: &str = "source.fixAll.sqlty";

/// The code action kind of `sqlty format`. Not `textDocument/formatting`, which would
/// take the place of the Python formatter.
pub const FORMAT: &str = "source.format.sqlty";

/// The code action kind of `sqlty rewrite`.
pub const REWRITE: &str = "source.rewrite.sqlty";

/// The code action kind of `sqlty strip`.
pub const STRIP: &str = "source.strip.sqlty";

/// One diagnostic of a buffer, with byte offsets into its text.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    pub fix: Vec<Edit>,
    /// The check it comes from, when that is not `sqlty check`.
    pub source: Option<String>,
    /// Other places of the buffer it is about, sent as `relatedInformation`.
    pub related: Vec<Related>,
}

/// A place of the buffer a [`Diagnostic`] points at besides its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Related {
    /// The first byte.
    pub start: usize,
    /// The byte after the last.
    pub end: usize,
    /// What is there.
    pub message: String,
}

/// How a rule is configured to report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// `error`: fails `sqlty check`.
    Error,
    /// `warn`: printed, does not fail.
    Warning,
}

/// Replace the bytes `start..end` with `replacement`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The first byte replaced.
    pub start: usize,
    /// The byte after the last replaced.
    pub end: usize,
    /// The new text.
    pub replacement: String,
}

/// What completion, hover, go to definition and highlighting read of a project for a
/// buffer, as its last check left it: the schema, how the file is read, and where its
/// helper calls pass a query.
#[derive(Clone)]
pub struct CompletionContext {
    /// The schema the buffer is checked against, shared: a reload swaps it.
    pub schema: Option<sqlty_sql::analyzer::Schema>,
    /// The SQL dialect.
    pub dialect: String,
    /// `[tool.sqlty] import-style`, which names the wrapper.
    pub import_style: Option<String>,
    /// Byte offsets, in the text last checked, of the string literals helper calls pass
    /// as their query.
    pub helper_starts: Vec<usize>,
    /// The SQL `schema` was loaded from, which go to definition reads names in.
    pub schema_sql: Option<Arc<str>>,
    /// Each file of `schema_sql`, and where it starts in it.
    pub schema_files: Vec<(PathBuf, usize)>,
    /// How the buffer names its queries, when it is a `.sql` query file; `None` for Python.
    pub query_format: Option<sqlty_python::queries::Format>,
}

/// The checks of one project, as `sqlty check ROOT` would run them on its buffers.
pub trait Workspace {
    /// Diagnostics of `text`, the buffer of the file `path`.
    fn check(&mut self, path: &Path, text: &str) -> Result<Vec<Diagnostic>, String>;
    /// `text` as `sqlty check --fix` would write it.
    fn fix(&mut self, path: &Path, text: &str) -> Result<String, String>;
    /// `text` as `sqlty format` would write it.
    fn format(&mut self, path: &Path, text: &str) -> Result<String, String>;
    /// `text` as `sqlty rewrite` would write it.
    fn rewrite(&mut self, path: &Path, text: &str) -> Result<String, String>;
    /// `text` as `sqlty strip` would write it.
    fn strip(&mut self, path: &Path, text: &str) -> Result<String, String>;
    /// Diagnostics by file that do not depend on the buffers: what the baseline's queries
    /// get against this schema. Asked once, after the workspace loads.
    fn breaking(&mut self) -> Result<Vec<(PathBuf, Vec<Diagnostic>)>, String> {
        Ok(Vec::new())
    }
    /// Read again the files of `paths` that changed on the disk; `false` when the
    /// workspace must be opened again instead.
    fn changed(&mut self, paths: &[PathBuf]) -> bool;
    /// What completion, hover, go to definition and highlighting in the buffer of `path`
    /// read, after [`Workspace::check`] read it; `None` offers none of them.
    fn completion(&mut self, _path: &Path) -> Option<CompletionContext> {
        None
    }
}

/// What the client configures, from the `initializationOptions` of `initialize`:
/// `{"breaking": {"against": "main", "direction": "both"}, "completion": {"enable": true},
/// "hover": {"enable": true}, "signatureHelp": {"enable": true}, "definition": {"enable":
/// true}, "highlighting": {"enable": true, "languages": ["python", "sql"]}, "typescript":
/// {"targets": [{"tag": "sql"}]}}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `sqlty.breaking.against`: the baseline of `sqlty breaking`; `None` checks no baseline.
    pub against: Option<String>,
    /// `sqlty.breaking.direction`: `backward`, `forward` or `both`.
    pub direction: Option<String>,
    /// `sqlty.completion.enable`: whether to complete names in queries; on unless `false`.
    pub completion: bool,
    /// `hover.enable`: whether to say what a word of a query is; on unless `false`.
    pub hover: bool,
    /// `signatureHelp.enable`: whether to show the overloads of a built-in function while
    /// its arguments are typed; on unless `false`.
    pub signature_help: bool,
    /// `definition.enable`: whether to go to where the schema or the query defines a name;
    /// on unless `false`.
    pub definition: bool,
    /// `highlighting.enable`: whether to send the SQL of checked strings as semantic
    /// tokens; on unless `false`.
    pub highlighting: bool,
    /// `highlighting.languages`: the language identifiers of the buffers to send tokens for,
    /// such as `python`, `sql` and `typescript`; `None` for all.
    pub highlighted: Option<Vec<String>>,
    /// `typescript.targets`: the `tag` of each target of `@sqlty/eslint-plugin`, whose
    /// templates are queries in TypeScript and JavaScript buffers; `sql` when not given.
    pub tags: Vec<String>,
}

impl Settings {
    fn new(options: Option<&serde_json::Value>) -> Self {
        let text = |pointer: &str| {
            options
                .and_then(|options| options.pointer(pointer))
                .and_then(serde_json::Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_string)
        };
        let enabled = |pointer: &str| {
            options
                .and_then(|options| options.pointer(pointer))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true)
        };
        Self {
            against: text("/breaking/against"),
            direction: text("/breaking/direction"),
            completion: enabled("/completion/enable"),
            hover: enabled("/hover/enable"),
            signature_help: enabled("/signatureHelp/enable"),
            definition: enabled("/definition/enable"),
            highlighting: enabled("/highlighting/enable"),
            highlighted: options
                .and_then(|options| options.pointer("/highlighting/languages"))
                .and_then(serde_json::Value::as_array)
                .map(|languages| {
                    languages
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_string)
                        .collect()
                }),
            tags: options
                .and_then(|options| options.pointer("/typescript/targets"))
                .and_then(serde_json::Value::as_array)
                .map_or_else(
                    || vec!["sql".to_string()],
                    |targets| {
                        targets
                            .iter()
                            .filter_map(|target| target.get("tag")?.as_str())
                            .map(str::to_string)
                            .collect()
                    },
                ),
        }
    }

    /// Whether to send semantic tokens for a buffer of the language identifier `language`.
    pub fn highlights(&self, language: &str) -> bool {
        self.highlighting
            && self
                .highlighted
                .as_ref()
                .is_none_or(|languages| languages.iter().any(|known| known == language))
    }
}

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

enum Job {
    Check(Uri),
    Source(lsp_server::RequestId, Uri, Vec<&'static str>),
    Reload(Vec<PathBuf>),
}

const SCRIPTS: [&str; 4] = [
    "typescript",
    "typescriptreact",
    "javascript",
    "javascriptreact",
];

struct Document {
    text: String,
    version: i32,
    language: String,
    diagnostics: Option<(i32, Vec<Diagnostic>)>,
    completion: Option<(String, CompletionContext)>,
}

#[derive(Clone)]
struct Shared {
    documents: Arc<Mutex<HashMap<Uri, Document>>>,
    background: Arc<Mutex<HashMap<Uri, Vec<lsp_types::Diagnostic>>>>,
    sender: Arc<RwLock<Option<Sender<Message>>>>,
    encoding: PositionEncodingKind,
    refresh: bool,
    requests: Arc<AtomicI32>,
    completion: bool,
    edit_range: bool,
    hover: bool,
    signature_help: bool,
    definition: bool,
    highlighting: Arc<Settings>,
    tags: Arc<sqlty_python::tagged::Tags>,
}

impl Document {
    fn python(&self) -> bool {
        self.language == "python"
    }

    fn sql(&self) -> bool {
        self.language == "sql"
    }
}

impl Shared {
    fn highlights(&self, document: &Document) -> bool {
        self.highlighting.highlights(&document.language)
    }

    fn documents(&self) -> std::sync::MutexGuard<'_, HashMap<Uri, Document>> {
        self.documents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn background(&self) -> std::sync::MutexGuard<'_, HashMap<Uri, Vec<lsp_types::Diagnostic>>> {
        self.background
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, message: impl Into<Message>) {
        if let Some(sender) = &*self.sender.read().unwrap_or_else(PoisonError::into_inner) {
            let _ = sender.send(message.into());
        }
    }

    fn close(&self) {
        *self.sender.write().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn message(&self, typ: MessageType, message: String) {
        self.send(Notification::new(
            ShowMessage::METHOD.to_string(),
            ShowMessageParams { typ, message },
        ));
    }

    fn log(&self, message: String) {
        self.send(Notification::new(
            LogMessage::METHOD.to_string(),
            LogMessageParams {
                typ: MessageType::ERROR,
                message,
            },
        ));
    }

    fn refresh(&self) {
        if self.refresh {
            let id = self.requests.fetch_add(1, Ordering::Relaxed);
            self.send(Request::new(
                format!("sqlty-{id}").into(),
                SemanticTokensRefresh::METHOD.to_string(),
                (),
            ));
        }
    }

    fn publish(&self, uri: Uri, diagnostics: Vec<lsp_types::Diagnostic>, version: Option<i32>) {
        self.send(Notification::new(
            PublishDiagnostics::METHOD.to_string(),
            PublishDiagnosticsParams::new(uri, diagnostics, version),
        ));
    }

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
                if self.documents().remove(&uri).is_some() {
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
                    self.reload(jobs, [params.text_document.uri].iter());
                }
            }
            DidChangeWatchedFiles::METHOD => {
                let Ok(params) =
                    serde_json::from_value::<lsp_types::DidChangeWatchedFilesParams>(params)
                else {
                    return;
                };
                let changed = params.changes.iter().map(|change| &change.uri);
                if params.changes.iter().any(|change| is_config(&change.uri)) {
                    self.reload(jobs, changed);
                }
            }
            _ => {}
        }
    }

    fn reload<'u>(&self, jobs: &mpsc::Sender<Job>, changed: impl Iterator<Item = &'u Uri>) {
        let _ = jobs.send(Job::Reload(changed.filter_map(uri::to_path).collect()));
        for uri in self.documents().keys() {
            let _ = jobs.send(Job::Check(uri.clone()));
        }
    }

    fn request(&self, request: Request, jobs: &mpsc::Sender<Job>) {
        match request.method.as_str() {
            CodeActionRequest::METHOD => self.code_action(request, jobs),
            Completion::METHOD => {
                let Ok(params) = serde_json::from_value::<CompletionParams>(request.params) else {
                    return self.invalid(request.id, "completion");
                };
                let found = self
                    .documents()
                    .get(&params.text_document_position.text_document.uri)
                    .filter(|document| self.completion && !document.sql())
                    .and_then(|document| {
                        completion::complete(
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
                        definition::definition(document, &self.tags, &params, &self.encoding)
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
                        hover::hover(document, &self.tags, &params, &self.encoding)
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
                        signature::signature_help(document, &self.tags, &params, &self.encoding)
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
                self.send(Response::new_ok(request.id, completion::resolve(item)));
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
            actions::quick_fixes(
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
                legend: highlight::legend(),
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
