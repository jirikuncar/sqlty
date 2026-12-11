use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use notify::RecursiveMode::Recursive;
use notify::{EventHandler, RecommendedWatcher, Watcher};

const QUIET: Duration = Duration::from_millis(10);
const LONGEST: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(100);

/// Batches of the paths changed under `roots`, until `interrupted` says so.
pub struct Changes {
    _watcher: RecommendedWatcher,
    events: Receiver<Vec<PathBuf>>,
    interrupted: Box<dyn FnMut() -> bool>,
}

impl Changes {
    /// Watch `roots`, each recursively; `Err` when the platform cannot.
    pub fn new(roots: &[PathBuf], interrupted: Box<dyn FnMut() -> bool>) -> Result<Self, String> {
        let (send, events) = channel();
        let changed = move |event: notify::Result<notify::Event>| {
            if let Some(event) = event.ok().filter(|event| !event.kind.is_access()) {
                let _ = send.send(event.paths);
            }
        };
        let watcher = watching(roots, changed).map_err(|error| error.to_string())?;
        Ok(Self {
            _watcher: watcher,
            events,
            interrupted,
        })
    }
}

fn watching(roots: &[PathBuf], changed: impl EventHandler) -> notify::Result<RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(changed)?;
    for root in roots.iter().filter(|root| root.exists()) {
        watcher.watch(root, Recursive)?;
    }
    Ok(watcher)
}

impl Iterator for Changes {
    type Item = Vec<PathBuf>;

    fn next(&mut self) -> Option<Vec<PathBuf>> {
        let mut batch = loop {
            if (self.interrupted)() {
                return None;
            }
            if let Ok(paths) = self.events.recv_timeout(POLL) {
                break paths;
            }
        };
        let first = Instant::now();
        while first.elapsed() < LONGEST {
            match self.events.recv_timeout(QUIET) {
                Ok(paths) => batch.extend(paths),
                Err(_) => break,
            }
        }
        batch.sort();
        batch.dedup();
        Some(batch)
    }
}
