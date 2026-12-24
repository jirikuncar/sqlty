use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use lsp_types::{CodeAction, CodeActionKind, CodeActionOrCommand, MessageType, OneOf, Uri};

use crate::editor::{diff, LineIndex};
use crate::highlight;
use crate::model::Workspace;
use crate::requests::{FIX_ALL, FORMAT, REWRITE, STRIP};
use crate::session::{Job, Settings, Shared};
use crate::transport::Outgoing;

pub(crate) fn work<W, F>(
    queue: &Receiver<Job>,
    shared: &Shared,
    roots: &[PathBuf],
    settings: &Settings,
    open: F,
) where
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String>,
{
    let mut workspaces = Workspaces {
        open,
        roots,
        settings,
        loaded: HashMap::new(),
    };
    while let Ok(first) = queue.recv() {
        let mut checks: Vec<Uri> = Vec::new();
        for job in std::iter::once(first).chain(queue.try_iter()) {
            match job {
                Job::Reload => workspaces.reload(shared),
                Job::Source(id, uri, kinds) => {
                    let actions: Vec<_> = kinds
                        .into_iter()
                        .filter_map(|kind| source_action(&mut workspaces, shared, &uri, kind))
                        .map(CodeActionOrCommand::CodeAction)
                        .collect();
                    shared.send(&Outgoing::response(id, actions));
                }
                Job::Check(uri) => {
                    checks.retain(|queued| *queued != uri);
                    checks.push(uri);
                }
                Job::Close(uri) => {
                    if workspaces.closed(&uri, shared) {
                        checks = shared.documents().keys().cloned().collect();
                    }
                }
            }
        }
        for uri in checks.into_iter().rev() {
            let version = shared.documents().get(&uri).map(|d| d.version);
            check(&mut workspaces, shared, uri.clone());
            answer_waiting(shared, &uri, version);
        }
    }
}

fn answer_waiting(shared: &Shared, uri: &Uri, checked: Option<i32>) {
    let waiting = shared
        .documents()
        .get_mut(uri)
        .filter(|d| d.diagnostics.is_some() || Some(d.version) == checked)
        .and_then(|d| d.waiting.take());
    for request in waiting.into_iter().flatten() {
        shared.read(request);
    }
}

struct Workspaces<'a, W, F> {
    open: F,
    roots: &'a [PathBuf],
    settings: &'a Settings,
    loaded: HashMap<PathBuf, Result<W, String>>,
}

impl<W, F> Workspaces<'_, W, F>
where
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String>,
{
    fn root(&self, path: &Path) -> Option<PathBuf> {
        self.roots
            .iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.components().count())
            .cloned()
            .or_else(|| path.parent().map(Path::to_path_buf))
    }

    fn of(&mut self, path: &Path, shared: &Shared) -> Option<&mut W> {
        let root = self.root(path)?;
        if !self.loaded.contains_key(&root) {
            self.load(root.clone(), shared);
        }
        self.loaded.get_mut(&root)?.as_mut().ok()
    }

    fn closed(&mut self, uri: &Uri, shared: &Shared) -> bool {
        let reopened = shared.documents().contains_key(uri);
        let path = crate::uri::to_path(uri).filter(|_| !reopened);
        let changed = (path.as_ref())
            .and_then(|path| Some(self.of(path, shared)?.closed(path)))
            .unwrap_or_default();
        if let Some(root) = path.filter(|_| changed).and_then(|path| self.root(&path)) {
            self.read_buffers(&root, shared);
        }
        changed
    }

    fn read_buffers(&mut self, root: &Path, shared: &Shared) {
        let open: Vec<(PathBuf, String)> = (shared.documents().iter())
            .filter(|(_, document)| document.python())
            .filter_map(|(uri, document)| Some((crate::uri::to_path(uri)?, document.text.clone())))
            .filter(|(path, _)| self.root(path).as_deref() == Some(root))
            .collect();
        if let Some(Ok(workspace)) = self.loaded.get_mut(root) {
            for (path, text) in open {
                workspace.buffer(&path, &text);
            }
        }
    }

    fn load(&mut self, root: PathBuf, shared: &Shared) {
        let mut loaded = (self.open)(&root, self.settings);
        match &mut loaded {
            Err(message) => shared.message(MessageType::ERROR, format!("sqlty: {message}")),
            Ok(workspace) => publish_breaking(workspace, shared),
        }
        self.loaded.insert(root.clone(), loaded);
        self.read_buffers(&root, shared);
    }

    fn reload(&mut self, shared: &Shared) {
        let stale: Vec<Uri> = shared.background().drain().map(|(uri, _)| uri).collect();
        let roots: Vec<PathBuf> = self.loaded.keys().cloned().collect();
        for root in roots {
            let kept = (self.loaded.get_mut(&root))
                .and_then(|loaded| loaded.as_mut().ok())
                .is_some_and(Workspace::changed);
            match self.loaded.get_mut(&root) {
                Some(Ok(workspace)) if kept => {
                    publish_breaking(workspace, shared);
                    self.read_buffers(&root, shared);
                }
                _ => self.load(root, shared),
            }
        }
        for uri in stale {
            let documents = shared.documents();
            if !documents.contains_key(&uri) && !shared.background().contains_key(&uri) {
                shared.publish(uri, Vec::new(), None);
            }
        }
    }
}

fn publish_breaking<W: Workspace>(workspace: &mut W, shared: &Shared) {
    let found = match workspace.breaking() {
        Ok(found) => found,
        Err(message) => {
            shared.log(format!("sqlty: checking the baseline: {message}"));
            return;
        }
    };
    for (path, diagnostics) in found {
        let (Ok(uri), Ok(text)) = (
            crate::uri::from_path(&path).ok_or(()),
            std::fs::read_to_string(&path),
        ) else {
            continue;
        };
        let index = LineIndex::new(&text, &shared.encoding);
        let published: Vec<_> = diagnostics
            .iter()
            .map(|d| crate::editor::diagnostic(d, &uri, &index))
            .collect();
        let documents = shared.documents();
        shared.background().insert(uri.clone(), published.clone());
        if !documents.contains_key(&uri) {
            shared.publish(uri, published, None);
        }
    }
}

fn check<W, F>(workspaces: &mut Workspaces<'_, W, F>, shared: &Shared, uri: Uri)
where
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String>,
{
    let Some((text, version, language)) = shared
        .documents()
        .get(&uri)
        .map(|d| (d.text.clone(), d.version, d.language.clone()))
    else {
        return;
    };
    let Some(path) = crate::uri::to_path(&uri) else {
        return;
    };
    let settings = &workspaces.settings;
    let enabled = settings.definition
        || (language != "sql" && settings.completion)
        || settings.highlights(&language);
    let Some(workspace) = workspaces.of(&path, shared) else {
        return;
    };
    let diagnostics = if crate::session::SCRIPTS.contains(&language.as_str()) {
        Vec::new()
    } else {
        match workspace.check(&path, &text) {
            Ok(diagnostics) => diagnostics,
            Err(message) => {
                shared.log(format!("sqlty: checking {}: {message}", path.display()));
                return;
            }
        }
    };
    let completion = enabled.then(|| workspace.completion(&path)).flatten();
    let mut documents = shared.documents();
    let Some(document) = documents.get_mut(&uri).filter(|d| d.version == version) else {
        return;
    };
    let index = LineIndex::new(&text, &shared.encoding);
    let published = diagnostics
        .iter()
        .map(|d| crate::editor::diagnostic(d, &uri, &index))
        .collect();
    document.diagnostics = Some((version, diagnostics));
    let schema = |document: &crate::Document| {
        document
            .completion
            .as_ref()
            .and_then(|(_, context)| context.schema.as_ref().map(std::sync::Arc::as_ptr))
    };
    let before = (
        highlight::reading(document.completion.as_ref(), &text),
        schema(document),
    );
    document.completion = completion.map(|context| (text.clone(), context));
    let unchanged = before
        == (
            highlight::reading(document.completion.as_ref(), &text),
            schema(document),
        );
    shared.publish(uri, published, Some(version));
    drop(documents);
    if !unchanged {
        shared.refresh();
    }
}

fn source_action<W, F>(
    workspaces: &mut Workspaces<'_, W, F>,
    shared: &Shared,
    uri: &Uri,
    kind: &'static str,
) -> Option<CodeAction>
where
    W: Workspace,
    F: FnMut(&Path, &Settings) -> Result<W, String>,
{
    let (text, version) = shared
        .documents()
        .get(uri)
        .filter(|d| d.python() || (d.sql() && kind == FIX_ALL))
        .map(|d| (d.text.clone(), d.version))?;
    let path = crate::uri::to_path(uri)?;
    let workspace = workspaces.of(&path, shared)?;
    let (title, done) = match kind {
        FORMAT => ("sqlty: format", workspace.format(&path, &text)),
        REWRITE => ("sqlty: rewrite", workspace.rewrite(&path, &text)),
        STRIP => ("sqlty: strip", workspace.strip(&path, &text)),
        _ => ("sqlty: fix all", workspace.fix(&path, &text)),
    };
    let done = done
        .map_err(|message| shared.log(format!("{title} {}: {message}", path.display())))
        .ok()?;
    let edit = diff(&text, &done, &LineIndex::new(&text, &shared.encoding))?;
    Some(CodeAction {
        title: title.to_string(),
        kind: Some(CodeActionKind::from(kind)),
        edit: Some(crate::editor::versioned(
            uri,
            Some(version),
            vec![OneOf::Left(edit)],
        )),
        ..CodeAction::default()
    })
}
