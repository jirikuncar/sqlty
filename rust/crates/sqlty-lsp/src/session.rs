use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use crossbeam_channel::Sender;
use lsp_server::{Message, Notification, Request};
use lsp_types::notification::{LogMessage, Notification as _, PublishDiagnostics, ShowMessage};
use lsp_types::request::{Request as _, SemanticTokensRefresh};
use lsp_types::{
    LogMessageParams, MessageType, PositionEncodingKind, PublishDiagnosticsParams,
    ShowMessageParams, Uri,
};

use crate::model::{CompletionContext, Diagnostic};

/// What the client configures, from the `initializationOptions` of `initialize`:
/// `{"breaking": {"against": "main", "direction": "both"}, "completion": {"enable": true},
/// "hover": {"enable": true}, "signatureHelp": {"enable": true}, "definition": {"enable":
/// true}, "highlighting": {"enable": true, "languages": ["python", "sql"]}}`.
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
    /// `highlighting.languages`: the languages of the buffers to send tokens for, among
    /// `python` and `sql`; `None` for both.
    pub highlighted: Option<Vec<String>>,
}

impl Settings {
    pub(crate) fn new(options: Option<&serde_json::Value>) -> Self {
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
        }
    }

    /// Whether to send semantic tokens for a Python buffer, or a `.sql` one.
    pub fn highlights(&self, python: bool) -> bool {
        let language = if python { "python" } else { "sql" };
        self.highlighting
            && self
                .highlighted
                .as_ref()
                .is_none_or(|languages| languages.iter().any(|known| known == language))
    }
}

pub(crate) enum Job {
    Check(Uri),
    Source(lsp_server::RequestId, Uri, Vec<&'static str>),
    Reload,
}

pub(crate) struct Document {
    pub(crate) text: String,
    pub(crate) version: i32,
    pub(crate) python: bool,
    pub(crate) diagnostics: Option<(i32, Vec<Diagnostic>)>,
    pub(crate) completion: Option<(String, CompletionContext)>,
}

#[derive(Clone)]
pub(crate) struct Shared {
    pub(crate) documents: Arc<Mutex<HashMap<Uri, Document>>>,
    pub(crate) background: Arc<Mutex<HashMap<Uri, Vec<lsp_types::Diagnostic>>>>,
    pub(crate) sender: Arc<RwLock<Option<Sender<Message>>>>,
    pub(crate) encoding: PositionEncodingKind,
    pub(crate) refresh: bool,
    pub(crate) requests: Arc<AtomicI32>,
    pub(crate) completion: bool,
    pub(crate) edit_range: bool,
    pub(crate) hover: bool,
    pub(crate) signature_help: bool,
    pub(crate) definition: bool,
    pub(crate) highlighting: [bool; 2],
}

impl Shared {
    pub(crate) fn highlights(&self, document: &Document) -> bool {
        self.highlighting[usize::from(document.python)]
    }

    pub(crate) fn documents(&self) -> std::sync::MutexGuard<'_, HashMap<Uri, Document>> {
        self.documents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn background(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<Uri, Vec<lsp_types::Diagnostic>>> {
        self.background
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn send(&self, message: impl Into<Message>) {
        if let Some(sender) = &*self.sender.read().unwrap_or_else(PoisonError::into_inner) {
            let _ = sender.send(message.into());
        }
    }

    pub(crate) fn close(&self) {
        *self.sender.write().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub(crate) fn message(&self, typ: MessageType, message: String) {
        self.send(Notification::new(
            ShowMessage::METHOD.to_string(),
            ShowMessageParams { typ, message },
        ));
    }

    pub(crate) fn log(&self, message: String) {
        self.send(Notification::new(
            LogMessage::METHOD.to_string(),
            LogMessageParams {
                typ: MessageType::ERROR,
                message,
            },
        ));
    }

    pub(crate) fn refresh(&self) {
        if self.refresh {
            let id = self.requests.fetch_add(1, Ordering::Relaxed);
            self.send(Request::new(
                format!("sqlty-{id}").into(),
                SemanticTokensRefresh::METHOD.to_string(),
                (),
            ));
        }
    }

    pub(crate) fn publish(
        &self,
        uri: Uri,
        diagnostics: Vec<lsp_types::Diagnostic>,
        version: Option<i32>,
    ) {
        self.send(Notification::new(
            PublishDiagnostics::METHOD.to_string(),
            PublishDiagnosticsParams::new(uri, diagnostics, version),
        ));
    }
}
