//! The language server of `sqlty server`: diagnostics, quick fixes, fix-all, completion,
//! hover, signature help, go to definition and SQL highlighting for Python files, the
//! diagnostics, go to definition and highlighting of `.sql` query files, and completion,
//! hover, signature help, go to definition and highlighting in the tagged templates of
//! TypeScript and JavaScript files.
//!
//! The protocol runs on the thread that calls [`serve`]. Checks run on one worker thread that
//! owns a [`Workspace`] per project root. The worker checks the newest text of each buffer
//! and publishes the result only while that text is current. Completion is answered on the
//! protocol thread from what the buffer's last check left (see [`CompletionContext`]), never
//! behind a check; so are hover, signature help and semantic tokens. Only a request before
//! the buffer's first check waits for it, as the worker loads the project.

#![cfg_attr(coverage_nightly, feature(coverage_attribute), allow(unused_features))]

use std::error::Error;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use crossbeam_channel::Sender;
use lsp_server::{ErrorCode, Notification, RequestId};
use lsp_types::notification::{
    DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument, DidOpenTextDocument,
    DidSaveTextDocument, Exit, Notification as _,
};
use lsp_types::request::{Initialize, Request as _, Shutdown};
use lsp_types::{
    CodeActionKind, CodeActionOptions, CodeActionProviderCapability, CompletionOptions,
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, DocumentFilter,
    HoverProviderCapability, InitializeParams, OneOf, PositionEncodingKind,
    SemanticTokensFullOptions, SemanticTokensOptions, SemanticTokensRegistrationOptions,
    SemanticTokensServerCapabilities, ServerCapabilities, ServerInfo, SignatureHelpOptions,
    StaticRegistrationOptions, TextDocumentContentChangeEvent, TextDocumentRegistrationOptions,
    TextDocumentSyncCapability, TextDocumentSyncKind, TextDocumentSyncOptions,
    TextDocumentSyncSaveOptions, Uri,
};

pub mod editor;
mod features;
mod highlight;
mod model;
mod requests;
mod session;
mod transport;
mod uri;
mod worker;

pub use model::{CompletionContext, Diagnostic, Edit, Related, Severity, Workspace};
pub use requests::{FIX_ALL, FORMAT, REWRITE, STRIP};
pub use session::Settings;
use session::{Document, Job, Shared, SCRIPTS};
use transport::{Incoming, Outgoing};

/// Serve on standard input and output, as `sqlty server` does.
pub fn stdio<W, F>(open: F) -> Result<(), Box<dyn Error + Send + Sync>>
where
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String> + Send + 'static,
{
    serve(io::stdin().lock(), io::stdout(), open)
}

/// How long [`serve`] waits at exit for a check still running before it returns anyway.
pub const EXIT_GRACE: Duration = Duration::from_secs(1);

/// Serve the client that writes framed JSON-RPC messages to `input` and reads the answers
/// from `output`, until it shuts the server down or closes `input`. `open` loads the
/// workspace of a project root with the client's settings; its error is shown to the user,
/// and the root's files go unchecked.
pub fn serve<O, W, F>(
    mut input: impl BufRead,
    output: O,
    open: F,
) -> Result<(), Box<dyn Error + Send + Sync>>
where
    O: Write + Send + 'static,
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String> + Send + 'static,
{
    let (sender, outgoing) = crossbeam_channel::unbounded();
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| transport::write(output, &outgoing));
        let served = run(&mut input, sender, open);
        writer.join().unwrap_or(Ok(()))?;
        served
    })
}

fn run<W, F>(
    input: &mut impl BufRead,
    sender: Sender<Vec<u8>>,
    open: F,
) -> Result<(), Box<dyn Error + Send + Sync>>
where
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String> + Send + 'static,
{
    let (id, params) = initialize_start(input, &sender)?;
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
    sender.send(serde_json::to_vec(&Outgoing::response(id, result))?)?;
    let shared = Shared {
        documents: Arc::default(),
        background: Arc::default(),
        sender: Arc::new(RwLock::new(Some(sender))),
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
    let served = shared.serve(input, &jobs);
    shared.close();
    drop(jobs);
    if done.recv_timeout(EXIT_GRACE) != Err(RecvTimeoutError::Timeout) {
        worker.join().map_err(|_| "the check worker panicked")?;
    }
    Ok(served?)
}

fn initialize_start(
    input: &mut impl BufRead,
    sender: &Sender<Vec<u8>>,
) -> Result<(RequestId, serde_json::Value), Box<dyn Error + Send + Sync>> {
    loop {
        match transport::read(input)?.ok_or("the client left before initialize")? {
            Incoming::Request(request) if request.method == Initialize::METHOD => {
                return Ok((request.id, request.params));
            }
            Incoming::Request(request) => sender.send(serde_json::to_vec(&Outgoing::error(
                request.id,
                ErrorCode::ServerNotInitialized,
                "initialize first".to_string(),
            ))?)?,
            _ => {}
        }
    }
}

impl Shared {
    fn serve(&self, input: &mut impl BufRead, jobs: &mpsc::Sender<Job>) -> io::Result<()> {
        while let Some(incoming) = transport::read(input)? {
            match incoming {
                Incoming::Request(request) if request.method == Shutdown::METHOD => {
                    self.send(&Outgoing::response(request.id, ()));
                    transport::read(input)?;
                    break;
                }
                Incoming::Notification(notification) if notification.method == Exit::METHOD => {
                    break;
                }
                Incoming::Request(request) => self.request(request, jobs),
                Incoming::Notification(notification) => self.notify(notification, jobs),
                Incoming::Opened(params) => self.opened(params, jobs),
                Incoming::Changed(params) => self.changed(params, jobs),
                Incoming::Response => {}
            }
        }
        Ok(())
    }

    fn notify(&self, notification: Notification, jobs: &mpsc::Sender<Job>) {
        let params = notification.params;
        match notification.method.as_str() {
            DidOpenTextDocument::METHOD => {
                if let Ok(params) = serde_json::from_value(params) {
                    self.opened(params, jobs);
                }
            }
            DidChangeTextDocument::METHOD => {
                if let Ok(params) = serde_json::from_value(params) {
                    self.changed(params, jobs);
                }
            }
            DidCloseTextDocument::METHOD => {
                let Ok(params) =
                    serde_json::from_value::<lsp_types::DidCloseTextDocumentParams>(params)
                else {
                    return;
                };
                let uri = params.text_document.uri;
                let mut documents = self.documents();
                if let Some(document) = documents.remove(&uri) {
                    let background = self.background().get(&uri).cloned();
                    self.publish(uri.clone(), background.unwrap_or_default(), None);
                    drop(documents);
                    if document.python() {
                        let _ = jobs.send(Job::Close(uri));
                    }
                    for request in document.waiting.into_iter().flatten() {
                        self.read(request);
                    }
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

    fn opened(&self, params: DidOpenTextDocumentParams, jobs: &mpsc::Sender<Job>) {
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

    fn changed(&self, params: DidChangeTextDocumentParams, jobs: &mpsc::Sender<Job>) {
        let uri = params.text_document.uri;
        if params.content_changes.is_empty() {
            return;
        }
        if let Some(document) = self.documents().get_mut(&uri) {
            for change in params.content_changes {
                apply(&mut document.text, change, &self.encoding);
            }
            document.version = params.text_document.version;
            let _ = jobs.send(Job::Check(uri));
        }
    }

    fn reload(&self, jobs: &mpsc::Sender<Job>) {
        let _ = jobs.send(Job::Reload);
        for uri in self.documents().keys() {
            let _ = jobs.send(Job::Check(uri.clone()));
        }
    }
}

fn apply(
    text: &mut String,
    change: TextDocumentContentChangeEvent,
    encoding: &PositionEncodingKind,
) {
    let Some(range) = change.range else {
        *text = change.text;
        return;
    };
    let (start, end) = editor::span(text, range, encoding);
    text.replace_range(start..end.max(start), &change.text);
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
                change: Some(TextDocumentSyncKind::INCREMENTAL),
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
