use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use crossbeam_channel::Sender;
use lsp_server::Request;
use lsp_types::notification::{LogMessage, Notification as _, PublishDiagnostics, ShowMessage};
use lsp_types::request::{Request as _, SemanticTokensRefresh};
use lsp_types::{
    LogMessageParams, MessageType, PositionEncodingKind, PublishDiagnosticsParams,
    ShowMessageParams, Uri,
};
use serde::Serialize;

use crate::model::{CompletionContext, Diagnostic};
use crate::transport::Outgoing;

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

pub(crate) enum Job {
    Check(Uri),
    Close(Uri),
    Source(lsp_server::RequestId, Uri, Vec<&'static str>),
    Reload,
}

pub(crate) const SCRIPTS: [&str; 4] = [
    "typescript",
    "typescriptreact",
    "javascript",
    "javascriptreact",
];

pub(crate) struct Document {
    pub(crate) text: String,
    pub(crate) version: i32,
    pub(crate) language: String,
    pub(crate) diagnostics: Option<(i32, Vec<Diagnostic>)>,
    pub(crate) completion: Option<(String, CompletionContext)>,
    pub(crate) waiting: Option<Vec<Request>>,
}

#[derive(Clone)]
pub(crate) struct Shared {
    pub(crate) documents: Arc<Mutex<BTreeMap<Uri, Document>>>,
    pub(crate) background: Arc<Mutex<HashMap<Uri, Vec<lsp_types::Diagnostic>>>>,
    pub(crate) sender: Arc<RwLock<Option<Sender<Vec<u8>>>>>,
    pub(crate) encoding: PositionEncodingKind,
    pub(crate) refresh: bool,
    pub(crate) requests: Arc<AtomicI32>,
    pub(crate) completion: bool,
    pub(crate) edit_range: bool,
    pub(crate) hover: bool,
    pub(crate) signature_help: bool,
    pub(crate) definition: bool,
    pub(crate) highlighting: Arc<Settings>,
    pub(crate) tags: Arc<sqlty_python::tagged::Tags>,
}

impl Document {
    pub(crate) fn python(&self) -> bool {
        self.language == "python"
    }

    pub(crate) fn sql(&self) -> bool {
        self.language == "sql"
    }
}

impl Shared {
    pub(crate) fn highlights(&self, document: &Document) -> bool {
        self.highlighting.highlights(&document.language)
    }

    pub(crate) fn documents(&self) -> std::sync::MutexGuard<'_, BTreeMap<Uri, Document>> {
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

    pub(crate) fn send<P: Serialize, R: Serialize>(&self, message: &Outgoing<P, R>) {
        if let (Some(sender), Ok(body)) = (
            &*self.sender.read().unwrap_or_else(PoisonError::into_inner),
            serde_json::to_vec(message),
        ) {
            let _ = sender.send(body);
        }
    }

    pub(crate) fn close(&self) {
        *self.sender.write().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub(crate) fn message(&self, typ: MessageType, message: String) {
        self.send(&Outgoing::notification(
            ShowMessage::METHOD,
            ShowMessageParams { typ, message },
        ));
    }

    pub(crate) fn log(&self, message: String) {
        self.send(&Outgoing::notification(
            LogMessage::METHOD,
            LogMessageParams {
                typ: MessageType::ERROR,
                message,
            },
        ));
    }

    pub(crate) fn refresh(&self) {
        if self.refresh {
            let id = self.requests.fetch_add(1, Ordering::Relaxed);
            self.send(&Outgoing::request(
                format!("sqlty-{id}").into(),
                SemanticTokensRefresh::METHOD,
            ));
        }
    }

    pub(crate) fn publish(
        &self,
        uri: Uri,
        diagnostics: Vec<lsp_types::Diagnostic>,
        version: Option<i32>,
    ) {
        self.send(&Outgoing::notification(
            PublishDiagnostics::METHOD,
            PublishDiagnosticsParams::new(uri, diagnostics, version),
        ));
    }
}
