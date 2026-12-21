use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sqlty_python::project::Read;

use crate::host::Host;
use crate::output::{normalize, pretty, Lines};
use crate::Report;

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    files: BTreeMap<String, Vec<Entry>>,
}

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
struct Entry {
    rule: String,
    lines: usize,
    start: usize,
    end: usize,
}

pub(crate) struct Baseline {
    pub(crate) path: PathBuf,
    pub(crate) update: bool,
}

impl Baseline {
    pub(crate) fn apply(
        &self,
        host: &mut dyn Host,
        reports: &[Report],
    ) -> Result<Vec<bool>, String> {
        let keys = self.keys(host, reports);
        if self.update {
            self.write(host, &keys)?;
            return Ok(vec![true; keys.len()]);
        }
        let mut left: HashMap<(String, Entry), usize> = HashMap::new();
        for (file, entries) in self.read(host)?.files {
            for entry in entries {
                *left.entry((file.clone(), entry)).or_default() += 1;
            }
        }
        Ok(keys
            .into_iter()
            .map(|key| match left.get_mut(&key) {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    true
                }
                _ => false,
            })
            .collect())
    }

    pub(crate) fn shown(&self, host: &dyn Host) -> String {
        let cwd = host.cwd();
        let path = self.path.strip_prefix(&cwd).unwrap_or(&self.path);
        path.display().to_string()
    }

    fn keys(&self, host: &dyn Host, reports: &[Report]) -> Vec<(String, Entry)> {
        let cwd = host.cwd();
        let directory = normalize(&cwd.join(&self.path));
        let directory = directory.parent().unwrap_or(&directory);
        let mut lines = HashMap::new();
        reports
            .iter()
            .map(|(path, diag, text)| {
                let absolute = normalize(&cwd.join(path));
                let file = absolute
                    .strip_prefix(directory)
                    .unwrap_or(&absolute)
                    .to_string_lossy()
                    .replace('\\', "/");
                let lines = lines
                    .entry(text.as_ptr())
                    .or_insert_with(|| Lines::new(text));
                let (start, end) = (
                    lines.position(diag.span.start),
                    lines.position(diag.span.end),
                );
                let entry = Entry {
                    rule: diag.rule.name().to_string(),
                    lines: end.line - start.line,
                    start: start.column.saturating_sub(indent(lines, start.line)),
                    end: end.column.saturating_sub(indent(lines, end.line)),
                };
                (file, entry)
            })
            .collect()
    }

    fn read(&self, host: &dyn Host) -> Result<File, String> {
        let shown = self.shown(host);
        let data = match host.files().read(&host.cwd().join(&self.path)) {
            Read::Text(data) => data,
            Read::Missing | Read::Unread => {
                return Err(format!(
                    "baseline {shown} does not exist; create it with --update-baseline"
                ))
            }
        };
        let file: File = jiter::serde::from_slice(&data)
            .map_err(|error| format!("baseline {shown} is not a sqlty baseline: {error}"))?;
        if file.version != VERSION {
            return Err(format!(
                "baseline {shown} has version {}, this sqlty reads version {VERSION}; \
                 recreate it with --update-baseline",
                file.version
            ));
        }
        Ok(file)
    }

    fn write(&self, host: &mut dyn Host, keys: &[(String, Entry)]) -> Result<(), String> {
        let mut files: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
        for (file, entry) in keys {
            files.entry(file.clone()).or_default().push(entry.clone());
        }
        for entries in files.values_mut() {
            entries.sort();
        }
        let data = pretty(&File {
            version: VERSION,
            files,
        });
        host.write(&host.cwd().join(&self.path), data.as_bytes())
    }
}

fn indent(lines: &Lines<'_>, line: usize) -> usize {
    let start = lines.starts[line - 1];
    let rest = &lines.text[start..];
    rest.len() - rest.trim_start_matches([' ', '\t']).len()
}
