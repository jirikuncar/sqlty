use foldhash::{HashMap, HashSet, HashSetExt};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

use super::files::{normalized, Files, Listing, Read};
use crate::params::is_field;
use crate::types::stdlib::{self, Version};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Directory {
    Missing,
    Plain,
    Package,
}

/// What the host's files told of packages.
#[derive(Default)]
pub struct Answers {
    directories: HashMap<PathBuf, Directory>,
    files: HashMap<PathBuf, bool>,
}

/// What the host's files tell of packages, each path asked once.
pub struct Packages {
    files: Box<dyn Files + Send + Sync>,
    known: RwLock<Answers>,
}

impl Packages {
    /// Packages as `files` lists them.
    pub fn new(files: Box<dyn Files + Send + Sync>) -> Self {
        Self {
            files,
            known: RwLock::default(),
        }
    }

    fn directory(&self, path: &Path) -> Directory {
        let known = self.known.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(&known) = known.directories.get(path) {
            return known;
        }
        drop(known);
        let found = match self.files.list(path) {
            Listing::Entries(entries) if entries.iter().any(|(name, _)| name == "__init__.py") => {
                Directory::Package
            }
            Listing::Entries(_) => Directory::Plain,
            Listing::Missing | Listing::Unread => Directory::Missing,
        };
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        known.directories.insert(path.to_path_buf(), found);
        found
    }

    fn is_package(&self, directory: &Path) -> bool {
        self.directory(directory) == Directory::Package
    }

    fn is_file(&self, path: &Path) -> bool {
        let known = self.known.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(&known) = known.files.get(path) {
            return known;
        }
        drop(known);
        let found = matches!(self.files.read(path), Read::Text(_));
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        known.files.insert(path.to_path_buf(), found);
        found
    }

    /// Forgets what the files told, which another process may have changed, and returns it.
    pub fn forget(&mut self) -> Answers {
        std::mem::take(self.known.get_mut().unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether the files tell what they told `before`.
    pub fn tell(&self, before: Answers) -> bool {
        (before.directories.into_iter()).all(|(path, told)| self.directory(&path) == told)
            && (before.files.into_iter()).all(|(path, told)| self.is_file(&path) == told)
    }

    /// The names the scripts of `folder` import the modules below it by, under Python
    /// `version`, when the project's `roots` come after `folder` on the import path.
    pub fn script(&self, folder: &Path, roots: &[PathBuf], version: Version) -> Script<'_> {
        let portions = std::iter::once(folder.to_path_buf()).chain(roots.iter().cloned());
        let own = Portions {
            name: String::new(),
            directories: portions.collect(),
            regular: true,
        };
        Script {
            packages: self,
            folder: folder.to_path_buf(),
            version,
            below: HashMap::from_iter([(folder.to_path_buf(), Some(own))]),
        }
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

struct Portions {
    name: String,
    directories: Vec<PathBuf>,
    regular: bool,
}

/// The names the scripts of one folder import the modules below it by.
pub struct Script<'p> {
    packages: &'p Packages,
    folder: PathBuf,
    version: Version,
    below: HashMap<PathBuf, Option<Portions>>,
}

impl Script<'_> {
    /// The name `path` is imported by as a module of a namespace package: `lib.rows` for
    /// `lib/rows.py`; `None` when only regular packages hold it, or when Python finds another
    /// module by that name.
    pub fn name(&mut self, path: &Path) -> Option<String> {
        let directory = path.parent()?;
        if !directory.starts_with(&self.folder) {
            return None;
        }
        let unread: Vec<&Path> = (directory.ancestors())
            .take_while(|at| !self.below.contains_key(*at))
            .collect();
        for at in unread.into_iter().rev() {
            let above = at
                .parent()
                .and_then(|above| self.below.get(above)?.as_ref());
            let found = above.and_then(|above| self.enter(above, at));
            self.below.insert(at.to_path_buf(), found);
        }
        let portions = self.below.get(directory)?.as_ref()?;
        let stem = stem(path);
        match stem.as_str() {
            _ if portions.regular => None,
            "__init__" => Some(portions.name.clone()),
            _ => (!self.packages.is_package(&directory.join(&stem)))
                .then(|| format!("{}.{stem}", portions.name)),
        }
    }

    fn enter(&self, above: &Portions, directory: &Path) -> Option<Portions> {
        let part = directory
            .file_name()?
            .to_str()
            .filter(|part| is_field(part))?;
        let first = above.name.is_empty();
        let name = match first {
            true => part.to_string(),
            false => format!("{}.{part}", above.name),
        };
        let mut directories = Vec::new();
        for portion in &above.directories {
            let at = portion.join(part);
            let kind = self.packages.directory(&at);
            if kind == Directory::Package {
                return (at == directory).then(|| Portions {
                    name,
                    directories: vec![at],
                    regular: above.regular,
                });
            }
            if self.packages.is_file(&portion.join(format!("{part}.py"))) {
                return None;
            }
            directories.extend((at == directory || kind == Directory::Plain).then_some(at));
        }
        (!first || !stdlib::is_module(part, self.version)).then_some(Portions {
            name,
            directories,
            regular: false,
        })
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
