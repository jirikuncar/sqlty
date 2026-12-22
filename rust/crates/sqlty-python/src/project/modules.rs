use foldhash::{HashMap, HashSet, HashSetExt};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

use super::files::{normalized, Files, Listing, Read};
use crate::params::is_field;
use crate::types::stdlib::{self, Version};

/// What the host's files tell of packages, each directory asked once.
pub struct Packages {
    files: Box<dyn Files + Send + Sync>,
    known: RwLock<HashMap<PathBuf, bool>>,
}

impl Packages {
    /// Packages as `files` lists them.
    pub fn new(files: Box<dyn Files + Send + Sync>) -> Self {
        Self {
            files,
            known: RwLock::default(),
        }
    }

    fn is_package(&self, directory: &Path) -> bool {
        self.asked(directory, || match self.files.list(directory) {
            Listing::Entries(entries) => entries.iter().any(|(name, _)| name == "__init__.py"),
            Listing::Missing | Listing::Unread => false,
        })
    }

    fn asked(&self, path: &Path, ask: impl FnOnce() -> bool) -> bool {
        let known = self.known.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(&known) = known.get(path) {
            return known;
        }
        drop(known);
        let found = ask();
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        known.insert(path.to_path_buf(), found);
        found
    }

    /// Forgets what the files told, which another process may have changed.
    pub fn forget(&mut self) {
        self.known
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    fn is_file(&self, path: &Path) -> bool {
        self.asked(path, || matches!(self.files.read(path), Read::Text(_)))
    }

    /// The name the scripts of `folder` import `path` by, below it, as a module of a
    /// namespace package: `lib.rows` for `lib/rows.py`; `None` when only regular packages hold
    /// it, or when Python `version` prefers another `lib`: a module beside it, or a package or
    /// module of one of `roots` or the standard library.
    pub fn namespaced(
        &self,
        folder: &Path,
        path: &Path,
        roots: &[PathBuf],
        version: Version,
    ) -> Option<String> {
        let name = nested_name(folder, path)?;
        let top = name.split('.').next()?;
        let below = || path.ancestors().skip(1).take_while(|at| *at != folder);
        let hidden = |at: &Path| !self.is_package(at) && self.is_file(&at.with_extension("py"));
        if below().all(|at| self.is_package(at)) || below().any(hidden) {
            return None;
        }
        let elsewhere = || {
            stdlib::is_module(top, version)
                || (roots.iter().map(|root| root.join(top)))
                    .any(|at| self.is_package(&at) || self.is_file(&at.with_extension("py")))
        };
        (self.is_package(&folder.join(top)) || !elsewhere()).then_some(name)
    }

    /// The directory the packages that hold `path` are in.
    pub fn package_root<'p>(&self, path: &'p Path) -> Option<&'p Path> {
        let directory = path.parent()?;
        directory
            .ancestors()
            .nth(self.package_path(directory).len())
    }

    /// Each of `roots` against `cwd`, resolved, that is a directory.
    pub fn roots(&self, roots: &[PathBuf], cwd: &Path) -> Vec<PathBuf> {
        roots
            .iter()
            .map(|root| self.files.canonical(&normalized(&cwd.join(root))))
            .filter(|root| matches!(self.files.list(root), Listing::Entries(_)))
            .collect()
    }

    /// The names of `directory` and its parents up through the packages, outermost first.
    pub fn package_path(&self, directory: &Path) -> Vec<String> {
        let mut names = Vec::new();
        let mut current = directory;
        while let (Some(parent), Some(name)) = (current.parent(), current.file_name()) {
            if !self.is_package(current) {
                break;
            }
            names.push(name.to_string_lossy().into_owned());
            current = parent;
        }
        names.reverse();
        names
    }

    /// The dotted names the resolved `path` is imported by, the likeliest first: its package
    /// path, then its path from each of the [`roots`](Self::roots), without and with the
    /// root's name. `pkg/__init__.py` is `pkg`.
    pub fn names(&self, path: &Path, roots: &[PathBuf]) -> Vec<String> {
        let directory = path.parent().unwrap_or(Path::new(""));
        let stem = stem(path);
        let mut parts = self.package_path(directory);
        if stem != "__init__" {
            parts.push(stem.clone());
        }
        let mut names = vec![parts.join(".")];
        for root in roots {
            let Some(relative) = strip(path, root) else {
                continue;
            };
            let mut relative: Vec<String> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            let last = relative.pop().map(|last| stem_of(&last));
            relative.extend(last.filter(|last| last != "__init__"));
            let name = root
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            names.push(relative.join("."));
            names.push(
                [name.unwrap_or_default()]
                    .into_iter()
                    .chain(relative)
                    .collect::<Vec<_>>()
                    .join("."),
            );
        }
        let mut found: Vec<String> = Vec::new();
        for name in names {
            if !name.is_empty() && !found.contains(&name) {
                found.push(name);
            }
        }
        match found.is_empty() {
            true => vec![stem],
            false => found,
        }
    }

    /// The checked directories (relative to `cwd`), the parents of the checked files and
    /// the package roots of `files`, resolved, each once.
    pub fn checked_roots(&self, paths: &[PathBuf], files: &[PathBuf], cwd: &Path) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = paths
            .iter()
            .map(|path| match self.files.list(&normalized(&cwd.join(path))) {
                Listing::Entries(_) => path.clone(),
                _ => path.parent().map(Path::to_path_buf).unwrap_or_default(),
            })
            .collect();
        let mut seen = HashSet::new();
        for directory in files.iter().filter_map(|file| file.parent()) {
            if !seen.insert(directory) {
                continue;
            }
            let mut root = directory;
            for _ in self.package_path(directory) {
                root = root.parent().unwrap_or(root);
            }
            roots.push(root.to_path_buf());
        }
        let resolved = unique(roots)
            .into_iter()
            .map(|root| self.files.canonical(&normalized(&cwd.join(root))));
        unique(resolved)
    }
}

/// Where `[[tool.sqlty.functions]]` modules are read from, the likeliest first:
/// `config_dir/src`, `config_dir`, the `checked` roots inside it, then `extra` (such as the
/// host's `sys.path`).
pub fn helper_roots(
    config_dir: Option<&Path>,
    checked: &[PathBuf],
    extra: &[PathBuf],
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(project) = config_dir {
        roots.extend([project.join("src"), project.to_path_buf()]);
    }
    let inside = checked
        .iter()
        .filter(|root| config_dir.is_none_or(|project| root.starts_with(project)));
    roots.extend(inside.cloned());
    roots.extend(extra.iter().cloned());
    unique(roots)
}

/// The files under `root` that may hold the module `module` (`a.b`), with the name each is
/// read as: `a/b.py` as `a.b`, then `a/b/__init__.py` as `a.b.__init__`.
pub fn module_files(root: &Path, module: &str) -> [(PathBuf, String); 2] {
    let mut file = root.to_path_buf();
    file.extend(module.split('.'));
    let init = file.join("__init__.py");
    file.set_extension("py");
    [
        (file, module.to_string()),
        (init, format!("{module}.__init__")),
    ]
}

fn nested_name(folder: &Path, path: &Path) -> Option<String> {
    let directory = path.strip_prefix(folder).ok()?.parent()?;
    let mut parts: Vec<String> = (directory.components())
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    let nested = !parts.is_empty() && parts.iter().all(|part| is_field(part));
    parts.extend(Some(stem(path)).filter(|stem| stem != "__init__"));
    nested.then(|| parts.join("."))
}

fn unique(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

fn strip(path: &Path, root: &Path) -> Option<PathBuf> {
    let depth = fold(path)
        .strip_prefix(fold(root))
        .ok()?
        .components()
        .count();
    let parts: Vec<_> = path.components().collect();
    (depth > 0).then(|| parts[parts.len() - depth..].iter().collect())
}

#[cfg(windows)]
fn fold(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

#[cfg(not(windows))]
fn fold(path: &Path) -> PathBuf {
    path.to_path_buf()
}

fn stem(path: &Path) -> String {
    path.file_name()
        .map(|name| stem_of(&name.to_string_lossy()))
        .unwrap_or_default()
}

fn stem_of(name: &str) -> String {
    let start = name.len() - name.trim_start_matches('.').len();
    match name[start..].rfind('.') {
        Some(dot) => name[..start + dot].to_string(),
        None => name.to_string(),
    }
}
