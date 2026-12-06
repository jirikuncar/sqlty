use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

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
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if let Ok(event) = event {
                    if !event.kind.is_access() {
                        let _ = send.send(event.paths);
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        for root in roots.iter().filter(|root| root.exists()) {
            watcher
                .watch(root, RecursiveMode::Recursive)
                .map_err(|error| format!("{}: {error}", root.display()))?;
        }
        Ok(Self {
            _watcher: watcher,
            events,
            interrupted,
        })
    }
}

impl Iterator for Changes {
    type Item = Vec<PathBuf>;

    fn next(&mut self) -> Option<Vec<PathBuf>> {
        let mut batch = loop {
            if (self.interrupted)() {
                return None;
            }
            match self.events.recv_timeout(POLL) {
                Ok(paths) => break paths,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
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
