use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use rayon::prelude::*;
use sqlty_python::calls::Helper;
use sqlty_python::checker::{self, Diagnostic, SiteKind};
use sqlty_python::diagnostic::{FieldKey, Found};
use sqlty_python::edit::apply_edits;
use sqlty_python::index::{
    defines_helpers, helpers_of, Builder, HelperIndex, Module as Indexed, Roots,
};
use sqlty_python::project::{
    self, helper_roots, normalized, Discovery, Files, FindError, Kind, Listing, Packages, Read,
};
use sqlty_python::queries;
use sqlty_python::rewriter::ImportStyle;
use sqlty_python::templates::may_mark;
use sqlty_python::types::info::Dict;
use sqlty_python::types::stdlib::Version;
use sqlty_python::types::symbols::Source;
use sqlty_sql::analyzer::{self, Schema};
use sqlty_sql::migrations::up_sections;
use sqlty_sql::Words;
use std::collections::{BTreeMap, BTreeSet};

use crate::files::Shared;
use crate::flags::Flags;
use crate::module::{self, check_module, Checker};
use crate::pool::{par_map, pool, STACK_RED_ZONE, STACK_SEGMENT};
use crate::settings::{Directory, FileSettings, Function, Schemas};

const READER_ROUNDS: usize = 4;

const SCRIPTS: [&str; 8] = ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];

type Configured = Vec<(
    (String, Option<PathBuf>, toml::Table),
    Result<Arc<Directory>, String>,
)>;

type CheckedSchema = (PathBuf, Vec<Diagnostic>, Arc<str>);

type Prepared = (PathBuf, Arc<FileSettings>, Arc<HelperIndex>);

struct Elsewhere {
    path: PathBuf,
    owners: BTreeSet<Option<String>>,
    needed: HashSet<FieldKey>,
}

type ProjectPaths = BTreeMap<Option<PathBuf>, Vec<PathBuf>>;

type Projects = (Vec<PathBuf>, ProjectPaths);

type Place = (Version, Option<PathBuf>);

type Folders = BTreeMap<PathBuf, Vec<(String, PathBuf)>>;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Search {
    roots: Vec<PathBuf>,
    own: Option<PathBuf>,
    version: Version,
}

impl Search {
    fn path(&self) -> &[PathBuf] {
        self.roots.get(..2).unwrap_or_default()
    }
}

#[derive(Default)]
struct Scripts {
    folders: BTreeMap<PathBuf, Search>,
    holding: HashMap<String, Vec<PathBuf>>,
}

impl Scripts {
    fn with(&self, name: &str) -> impl Iterator<Item = (&PathBuf, &Search)> {
        let top = name.split('.').next().unwrap_or(name);
        let holding = self.holding.get(top).into_iter().flatten();
        holding.filter_map(|folder| self.folders.get_key_value(folder))
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Followed {
    path: PathBuf,
    text: String,
    below: Option<(PathBuf, String)>,
}

type Overlay = (Arc<HelperIndex>, Arc<HelperIndex>);

struct Module {
    text: Arc<str>,
    names: Vec<String>,
    resolved: PathBuf,
    source: Arc<Indexed>,
    helpers: Dict<Helper>,
    project: Option<PathBuf>,
}

impl Module {
    fn parsed(&self) -> Option<Arc<Source>> {
        self.source.load()
    }

    fn read_as(self, (version, project): Place, parse: bool) -> Self {
        if self.source.version() == version {
            return Module { project, ..self };
        }
        let name = self.source.name().to_string();
        let source = Arc::new(Indexed::new(Arc::clone(&self.text), &name, version));
        let helpers = (parse && defines_helpers(&self.text))
            .then(|| source.source().map(|parsed| helpers_of(parsed)))
            .flatten()
            .unwrap_or_default();
        Module {
            source,
            helpers,
            project,
            ..self
        }
    }
}

/// How [`Workspace::open`] reads the paths.
pub struct Options {
    /// The command line's settings over the configuration files.
    pub flags: Flags,
    /// Which files a directory's walk keeps.
    pub discovery: Discovery,
    /// The Python the sources are read as.
    pub version: Version,
    /// Where `[[tool.sqlty.functions]]` modules are also looked for: the host's `sys.path`.
    pub extra_roots: Vec<PathBuf>,
    /// `--force-exclude`: the excludes apply to the paths named too.
    pub force_exclude: bool,
    /// Whether the modules are parsed for checks; a rewrite parses them only when one
    /// marks a t-string.
    pub parse: bool,
}

/// The project of the paths of a command line, or of an editor's root.
pub struct Workspace {
    files: Shared,
    paths: Vec<PathBuf>,
    roots: Vec<PathBuf>,
    version: Version,
    extra_roots: Vec<PathBuf>,
    flags: Flags,
    discovery: Discovery,
    packages: Packages,
    schemas: Schemas,
    directories: HashMap<PathBuf, Result<Arc<Directory>, String>>,
    order: Vec<PathBuf>,
    followed: Vec<PathBuf>,
    whole: bool,
    modules: HashMap<PathBuf, Module>,
    unreadable: Vec<(PathBuf, String)>,
    checked: HashMap<PathBuf, Arc<Found>>,
    elsewhere: Option<Elsewhere>,
    index: Option<Arc<HelperIndex>>,
    scoped: BTreeMap<Option<PathBuf>, Arc<HelperIndex>>,
    projects: Option<Projects>,
    shared: Option<Arc<HelperIndex>>,
    folders: Option<Folders>,
    overlays: HashMap<PathBuf, Overlay>,
    home: PathBuf,
    configured: HashMap<(Vec<Function>, Option<PathBuf>), Arc<HelperIndex>>,
    resolved: Mutex<HashMap<PathBuf, PathBuf>>,
    configs: Mutex<Configured>,
    force_exclude: bool,
    parse: bool,
}

/// A schema of a configuration under the paths: one database, and what each of its
/// files is checked with.
pub struct SchemaSource {
    /// The directory whose configuration names it.
    pub directory: PathBuf,
    /// Its `[tool.sqlty.databases]` name, `default` for the project's own.
    pub database: String,
    /// What the database is checked with.
    pub settings: Arc<FileSettings>,
    /// For each of `settings.schema_files`: `settings` with the overrides its path matches.
    pub files: Vec<Arc<FileSettings>>,
    /// For each of `settings.migration_files`: `settings` with the overrides its path
    /// matches.
    pub migrations: Vec<Arc<FileSettings>>,
}

/// What completion reads of a buffer.
pub struct Completion {
    /// The schema the buffer is checked against.
    pub schema: Option<Schema>,
    /// The SQL dialect.
    pub dialect: &'static str,
    /// `import-style`.
    pub import_style: Option<String>,
    /// Where the helper calls of the buffer pass a query: byte offsets of the literals.
    pub helper_starts: Vec<usize>,
    /// The SQL the schema was loaded from.
    pub schema_sql: Option<Arc<str>>,
    /// Each file of `schema_sql`, and where it starts in it.
    pub schema_files: Vec<(PathBuf, usize)>,
    /// How the buffer names its queries, when it is a `.sql` file the project's `queries`
    /// name; `None` for a Python module.
    pub query_format: Option<queries::Format>,
}

impl Workspace {
    /// The project under `root`, as the language server reads it: the nearest
    /// configuration of each directory, no flags.
    pub fn root(
        root: &Path,
        files: Arc<dyn Files + Send + Sync>,
        version: Version,
        extra_roots: Vec<PathBuf>,
    ) -> Result<Self, String> {
        let files = Shared(files);
        let root = files.canonical(root);
        let options = Options {
            flags: Flags {
                cwd: root.clone(),
                ..Flags::default()
            },
            discovery: Discovery::new(Box::new(files.clone()), &root),
            version,
            extra_roots,
            force_exclude: false,
            parse: true,
        };
        let mut workspace = Self::open(std::slice::from_ref(&root), files, options)?;
        workspace.settings(&root.join("__init__.py"))?;
        Ok(workspace)
    }

    /// The Python files of `paths` (relative to `options.flags.cwd`) and their project: a
    /// file is read whatever its excludes (without `force_exclude`), a directory walked. A
    /// configuration or schema file stands for its project's directory.
    pub fn open(paths: &[PathBuf], files: Shared, options: Options) -> Result<Self, String> {
        let Options {
            flags,
            discovery,
            version,
            extra_roots,
            force_exclude,
            parse,
        } = options;
        let mut workspace = Self {
            packages: Packages::new(Box::new(files.clone())),
            files,
            paths: Vec::new(),
            roots: Vec::new(),
            version,
            extra_roots,
            flags,
            discovery,
            schemas: Schemas::default(),
            directories: HashMap::new(),
            order: Vec::new(),
            followed: Vec::new(),
            whole: true,
            modules: HashMap::new(),
            unreadable: Vec::new(),
            checked: HashMap::new(),
            elsewhere: None,
            index: None,
            scoped: BTreeMap::new(),
            projects: None,
            shared: None,
            folders: None,
            overlays: HashMap::new(),
            home: PathBuf::new(),
            configured: HashMap::new(),
            resolved: Mutex::default(),
            configs: Mutex::default(),
            force_exclude,
            parse,
        };
        workspace.home = (workspace.files).canonical(&normalized(&workspace.flags.cwd));
        workspace.paths = workspace.project_paths(paths)?;
        let kinds: Vec<(PathBuf, Option<Kind>)> = (workspace.paths.iter())
            .map(|path| (workspace.absolute(path), workspace.kind(path)))
            .collect();
        let walked = |file: &Path| {
            (kinds.iter()).any(|(dir, kind)| *kind == Some(Kind::Dir) && file.starts_with(dir))
        };
        workspace.whole =
            !(kinds.iter()).any(|(path, kind)| *kind == Some(Kind::File) && !walked(path));
        workspace.roots = workspace
            .packages
            .roots(&workspace.paths, &workspace.flags.cwd);
        if !workspace.whole {
            let named: Vec<PathBuf> = (workspace.paths.iter())
                .map(|path| workspace.resolved(path))
                .collect();
            for path in named {
                let projects = workspace.project_roots(&path);
                workspace.roots.extend(projects);
            }
            workspace.roots.sort();
            workspace.roots.dedup();
        }
        let collected = workspace.collect(force_exclude)?;
        let (directories, read) = pool().install(|| {
            rayon::join(
                || workspace.directories_of(&collected),
                || {
                    collected
                        .par_iter()
                        .map(|path| {
                            let text = workspace.decoded(path)?;
                            Ok(workspace.module(path, Arc::from(text), parse))
                        })
                        .collect::<Vec<Result<Module, String>>>()
                },
            )
        });
        workspace.directories.extend(directories);
        for (path, read) in collected.into_iter().zip(read) {
            match read {
                Ok(module) => {
                    let directory = workspace.directory_at(parent(&module.resolved))?;
                    let module = module.read_as(place(&directory), parse);
                    workspace.order.push(path.clone());
                    workspace.modules.insert(path, module);
                }
                Err(why) => {
                    workspace.settings(&path)?;
                    workspace.unreadable.push((path, why));
                }
            }
        }
        workspace.follow();
        Ok(workspace)
    }

    /// The path `key` of the configuration of the paths, absolute; an error when the paths
    /// configure different ones.
    pub fn configured_path(&self, key: &str) -> Result<Option<PathBuf>, String> {
        let directories: Vec<PathBuf> = self
            .paths
            .iter()
            .map(|path| self.flags.cwd.join(path))
            .collect();
        self.flags.common_path(key, &directories, &self.discovery)
    }

    /// The Python files read, in the order of the command line.
    pub fn files(&self) -> &[PathBuf] {
        &self.order
    }

    /// The files that could not be read or are not UTF-8, with why: `unreadable`, or
    /// `invalid start byte at byte 3`.
    pub fn unreadable(&self) -> &[(PathBuf, String)] {
        &self.unreadable
    }

    /// The text of a read file.
    pub fn text(&self, path: &Path) -> Option<&str> {
        self.shared_text(path).map(|text| &**text)
    }

    /// The text of a read file, to hold without a copy.
    pub fn shared_text(&self, path: &Path) -> Option<&Arc<str>> {
        self.modules.get(path).map(|module| &module.text)
    }

    /// The module names a read file is imported by, the first its own.
    pub fn names(&self, path: &Path) -> Option<&[String]> {
        self.modules.get(path).map(|module| &*module.names)
    }

    /// What the schemas and configurations could not read since the last call.
    pub fn warnings(&self) -> Vec<String> {
        let read: BTreeSet<(&Path, &str)> = (self.directories.values())
            .filter_map(|made| made.as_ref().ok())
            .flat_map(|directory| directory.named())
            .filter_map(|(_, settings)| Some((settings.base.as_deref()?, settings.dialect)))
            .collect();
        let warnings = read
            .into_iter()
            .flat_map(|(base, dialect)| sqlty_format::warnings(dialect, base));
        for warning in warnings {
            self.schemas.warn(warning);
        }
        self.schemas.warnings()
    }

    /// Replace the text of the module at `path`, as an editor's buffer does; whether it
    /// changed.
    pub fn update(&mut self, path: &Path, text: &str) -> bool {
        if self
            .modules
            .get(path)
            .is_some_and(|module| *module.text == *text)
        {
            return false;
        }
        let module = self.module(path, Arc::from(text), true);
        let place = self.place_at(&module.resolved);
        let module = module.read_as(place, true);
        let plain = |module: &Module| module.helpers.is_empty() && !module.source.imports_as();
        let read_as = |index: &HelperIndex, old: &Module| {
            (self.shared_names(old).iter()).all(|name| {
                index
                    .module(name)
                    .is_some_and(|read| Arc::ptr_eq(read, &old.source))
            })
        };
        let kept = plain(&module)
            && (self.modules.get(path)).is_some_and(|old| {
                plain(old)
                    && old.names == module.names
                    && self.index.as_ref().is_some_and(|index| read_as(index, old))
            });
        self.configured.clear();
        if kept {
            self.forget_readers(path, &module);
            self.overlays.clear();
            let (names, source) = (self.shared_names(&module), &module.source);
            let old = self.index.take();
            self.index = old.as_ref().map(|index| index.replaced(names, source));
            let project = module.project.clone();
            self.shared = None;
            for (base, index) in &mut self.scoped {
                *index = match (&old, &self.index) {
                    (Some(old), Some(new)) if Arc::ptr_eq(index, old) => Arc::clone(new),
                    _ if base
                        .as_deref()
                        .is_none_or(|base| within(base, project.as_deref())) =>
                    {
                        index.replaced(names, source)
                    }
                    _ => continue,
                };
            }
        } else {
            self.forget_index();
            self.forget_checked();
        }
        if self.modules.insert(path.to_path_buf(), module).is_none() {
            self.order.push(path.to_path_buf());
        }
        true
    }

    fn forget_readers(&mut self, path: &Path, module: &Module) {
        self.checked.remove(path);
        let checked = self.checked.par_iter().map(|(path, _)| path).collect();
        let Some(stale) = self.readers(&[module], checked) else {
            self.forget_checked();
            return;
        };
        self.elsewhere =
            (self.elsewhere.take()).filter(|elsewhere| elsewhere.path == path && stale.is_empty());
        for path in &stale {
            self.checked.remove(path);
        }
    }

    fn forget_checked(&mut self) {
        self.checked.clear();
        self.elsewhere = None;
    }

    fn readers(&self, modules: &[&Module], mut among: Vec<&PathBuf>) -> Option<Vec<PathBuf>> {
        let (mut words, mut packages) = (HashSet::new(), Vec::new());
        let mut found = Vec::new();
        for module in modules {
            reached(module, &mut words, &mut packages);
        }
        for _ in 0..READER_ROUNDS {
            if among.is_empty() || (words.is_empty() && packages.is_empty()) {
                return Some(found);
            }
            let named = Words::new(words.iter().map(String::as_str));
            let (stale, rest): (Vec<&PathBuf>, Vec<&PathBuf>) = pool().install(|| {
                among.into_par_iter().partition(|path| {
                    let module = &self.modules[*path];
                    (!words.is_empty()
                        && named
                            .regex()
                            .is_none_or(|named| named.is_match(&module.text)))
                        || (packages.iter()).any(|package| module.resolved.starts_with(package))
                })
            });
            (words, packages) = (HashSet::new(), Vec::new());
            for module in stale.iter().filter_map(|path| self.modules.get(*path)) {
                reached(module, &mut words, &mut packages);
            }
            found.extend(stale.into_iter().cloned());
            among = rest;
        }
        None
    }

    /// Read again the modules at `paths` that the workspace checks, and those linked to
    /// them; `None` when one is new, gone or not UTF-8, which [`Workspace::changed`] reads
    /// instead.
    pub fn reread(&mut self, paths: &[PathBuf]) -> Option<bool> {
        let mut known: HashMap<&Path, Vec<&PathBuf>> = HashMap::new();
        for (path, module) in &self.modules {
            known.entry(&module.resolved).or_default().push(path);
        }
        let mut texts = Vec::with_capacity(paths.len());
        for path in paths {
            let text = self.decoded(path).ok()?;
            let modules = known.get(self.resolved(path).as_path())?;
            texts.extend(
                modules
                    .iter()
                    .map(|module| ((*module).clone(), text.clone())),
            );
        }
        if texts.len() > 1 {
            self.forget_index();
        }
        let mut changed = false;
        let mut imports_moved = false;
        for (path, text) in texts {
            let before = (!self.whole).then(|| self.imports(&path));
            changed |= self.update(&path, &text);
            imports_moved |= before.is_some_and(|before| before != self.imports(&path));
        }
        Some(changed | (imports_moved && self.refollow()))
    }

    /// The directories a file watcher watches for `check --watch`: the checked paths, the
    /// directory of each configuration and those of its schema and query files, and the
    /// projects of named files.
    pub fn watched(&mut self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = self.paths.iter().map(|path| self.absolute(path)).collect();
        if !self.whole {
            let named: Vec<PathBuf> = found.iter().map(|path| self.resolved(path)).collect();
            for path in named {
                let roots = self.project_roots(&path);
                found.extend(
                    roots
                        .into_iter()
                        .filter(|root| self.kind(root) == Some(Kind::Dir)),
                );
            }
        }
        for (base, schemas) in self.configured_files() {
            found.extend(base);
            found.extend(schemas.iter().map(|file| parent(file).to_path_buf()));
        }
        found.sort();
        found.dedup();
        let nested: Vec<PathBuf> = (found.iter())
            .filter(|path| {
                found
                    .iter()
                    .any(|other| other != *path && path.starts_with(other))
            })
            .cloned()
            .collect();
        found.retain(|path| !nested.contains(path));
        found
    }

    /// The schema files of the configurations of the checked files, and their directories.
    pub fn read_files(&mut self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = (self.configured_files().into_iter())
            .flat_map(|(base, schemas)| base.into_iter().chain(schemas))
            .collect();
        found.sort();
        found.dedup();
        found
    }

    fn configured_files(&mut self) -> Vec<(Option<PathBuf>, Vec<PathBuf>)> {
        for path in self.order.clone() {
            let _ = self.directory(&path);
        }
        let directories = self
            .directories
            .values()
            .filter_map(|made| made.as_ref().ok());
        directories
            .flat_map(|directory| directory.named().map(|(_, settings)| settings))
            .map(|settings| (settings.base.clone(), settings.schema_files.to_vec()))
            .collect()
    }

    /// Whether the walk leaves `path` out: an exclude or an ignore file names it.
    pub fn excluded(&self, path: &Path) -> bool {
        self.discovery.is_excluded(path).unwrap_or(false)
    }

    /// Read again the configurations, schemas and modules after an editor's file watcher
    /// reports a change: it watches only some files, and a checkout changes any of them.
    /// Whether a module was added, removed or changed.
    pub fn changed(&mut self) -> Result<bool, String> {
        self.directories.clear();
        self.configs
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.schemas.age();
        self.discovery.forget();
        let told = self.packages.forget();
        let collected = self.collect(self.force_exclude)?;
        let this = &*self;
        let read: Vec<_> = pool().install(|| {
            collected
                .par_iter()
                .map(|path| {
                    let text = this.decoded(path)?;
                    let known = this.modules.get(path);
                    let named = |module: &Module| {
                        module.names == this.packages.names(&module.resolved, &this.roots)
                    };
                    Ok(known
                        .is_none_or(|module| *module.text != *text || !named(module))
                        .then(|| this.module(path, Arc::from(text), this.parse)))
                })
                .collect()
        });
        let same_packages = self.packages.tell(told);
        self.unreadable.clear();
        let mut order = Vec::new();
        let mut stale = false;
        for (path, read) in collected.into_iter().zip(read) {
            match read {
                Ok(Some(module)) => {
                    let place = self.place_at(&module.resolved);
                    let module = module.read_as(place, self.parse);
                    self.modules.insert(path.clone(), module);
                    stale = true;
                    order.push(path);
                }
                Ok(None) => order.push(path),
                Err(why) => self.unreadable.push((path, why)),
            }
        }
        let moved = stale || order != self.order;
        if stale || order.len() + self.followed.len() < self.modules.len() {
            let kept: HashSet<&PathBuf> = order.iter().chain(&self.followed).collect();
            self.modules.retain(|path, _| kept.contains(path));
            self.forget_index();
            self.configured.clear();
        }
        if !same_packages {
            self.forget_index();
            self.configured.clear();
        }
        self.forget_checked();
        self.order = order;
        let followed = self.refollow();
        Ok(moved || followed || !same_packages)
    }

    fn refollow(&mut self) -> bool {
        let before: Vec<(PathBuf, Arc<str>)> = (self.followed.drain(..))
            .filter_map(|path| self.modules.remove(&path).map(|module| (path, module.text)))
            .collect();
        self.follow();
        let after =
            (self.followed.iter()).filter_map(|path| Some((path, &self.modules.get(path)?.text)));
        let same = before.len() == self.followed.len()
            && before
                .iter()
                .zip(after)
                .all(|((a, x), (b, y))| a == b && x == y);
        if !same {
            self.forget_index();
            self.configured.clear();
        }
        !same
    }

    fn imports(&self, path: &Path) -> Option<Vec<String>> {
        let module = self.modules.get(path)?;
        let parts: Vec<_> = (module.resolved.iter().map(|part| part.to_string_lossy())).collect();
        Some(imported(&module.source.renamed(&parts.join("."))))
    }

    fn follow(&mut self) {
        if !self.parse {
            return;
        }
        let named: HashSet<&PathBuf> = self.paths.iter().collect();
        let mut frontier: Vec<(PathBuf, Vec<String>)> = (self.order.iter())
            .filter(|path| named.contains(path))
            .filter_map(|path| self.modules.get(path))
            .map(|module| (module.resolved.clone(), imported(&module.source)))
            .collect();
        if frontier.is_empty() {
            return;
        }
        let mut seen: HashSet<PathBuf> = (self.order.iter())
            .filter_map(|path| Some(self.modules.get(path)?.resolved.clone()))
            .collect();
        let scripts = self.scripts(frontier.iter().map(|(resolved, _)| resolved));
        let mut known: HashSet<(String, Search)> = HashSet::new();
        let mut tried: HashSet<String> = HashSet::new();
        let mut below: HashSet<(PathBuf, PathBuf)> = HashSet::new();
        while !frontier.is_empty() {
            let mut found: Vec<Followed> = Vec::new();
            for (resolved, names) in frontier {
                let search = self.search(&resolved);
                for name in names {
                    if tried.insert(name.clone()) {
                        found.extend(
                            (scripts.with(&name))
                                .filter_map(|(folder, search)| self.below(&name, folder, search)),
                        );
                    }
                    if known.insert((name.clone(), search.clone())) {
                        found.extend(self.rooted(&name, &search.roots));
                        found.extend(self.rooted(&name, search.own.as_slice()));
                    }
                }
            }
            found.sort();
            frontier = Vec::new();
            for found in found {
                let module = self.module(&found.path, Arc::from(found.text), true);
                let resolved = module.resolved.clone();
                let unread = seen.insert(resolved.clone());
                let at =
                    (found.below).filter(|(at, _)| below.insert((at.clone(), resolved.clone())));
                if let Some((_, name)) = at {
                    let names = imported(&module.source.renamed(&name));
                    frontier.push((resolved.clone(), names));
                }
                if !unread {
                    continue;
                }
                frontier.push((resolved, imported(&module.source)));
                let place = self.place_at(&module.resolved);
                let module = module.read_as(place, true);
                self.modules.insert(found.path.clone(), module);
                self.followed.push(found.path);
            }
        }
    }

    fn scripts<'m>(&mut self, named: impl Iterator<Item = &'m PathBuf>) -> Scripts {
        let mut scripts = Scripts::default();
        let mut named: Vec<(PathBuf, &PathBuf)> = named
            .filter_map(|path| Some((self.packages.package_root(path)?.to_path_buf(), path)))
            .collect();
        named.sort_by(|a, b| a.0.cmp(&b.0));
        named.dedup_by(|a, b| a.0 == b.0);
        for (folder, resolved) in named {
            let search = self.search(resolved);
            scripts.folders.insert(folder, search);
        }
        for folder in scripts.folders.keys() {
            let Listing::Entries(entries) = self.files.list(folder) else {
                continue;
            };
            for (name, _) in entries {
                let top = name.strip_suffix(".py").unwrap_or(&name).to_string();
                let holding = scripts.holding.entry(top).or_default();
                holding.push(folder.clone());
            }
        }
        scripts
    }

    fn project_roots(&mut self, resolved: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut at = parent(resolved).to_path_buf();
        while let Some(base) = (self.directory_at(&at).ok())
            .and_then(|directory| directory.base().map(|base| self.files.canonical(base)))
            .filter(|base| at.starts_with(base) && !found.contains(base))
        {
            at = parent(&base).to_path_buf();
            found.push(base);
        }
        match found.is_empty() {
            true => vec![self.files.canonical(&self.flags.cwd)],
            false => found,
        }
    }

    fn search(&mut self, resolved: &Path) -> Search {
        let projects = self.project_roots(resolved);
        let mut roots: Vec<PathBuf> = (projects.into_iter())
            .flat_map(|project| {
                let above = parent(&project).to_path_buf();
                [project.join("src"), project, above]
            })
            .collect();
        roots.dedup();
        let own = self.packages.package_root(resolved);
        Search {
            own: (own.filter(|own| !roots.iter().any(|root| root == own))).map(Path::to_path_buf),
            roots,
            version: self.place_at(resolved).0,
        }
    }

    fn rooted(&self, name: &str, roots: &[PathBuf]) -> Option<Followed> {
        (roots.iter())
            .flat_map(|root| project::module_files(root, name))
            .find_map(|(path, _)| {
                let found = self.found(path, None)?;
                let names = self
                    .packages
                    .names(&self.resolved(&found.path), &self.roots);
                names.iter().any(|known| known == name).then_some(found)
            })
    }

    fn below(&self, name: &str, folder: &Path, search: &Search) -> Option<Followed> {
        (project::module_files(folder, name).into_iter()).find_map(|(path, _)| {
            let at = (folder.to_path_buf(), name.to_string());
            let found = self.found(path, Some(at))?;
            let resolved = self.resolved(&found.path);
            let named = match self.packages.package_root(&resolved) == Some(folder) {
                true => self.packages.names(&resolved, &[]).into_iter().next(),
                false => {
                    let mut script = self.packages.script(folder, search.path(), search.version);
                    script.name(&resolved)
                }
            };
            (named.as_deref() == Some(name)).then_some(found)
        })
    }

    fn found(&self, path: PathBuf, below: Option<(PathBuf, String)>) -> Option<Followed> {
        let text = self.decoded(&path).ok()?;
        (!self.discovery.skips(&path).unwrap_or(false)).then_some(Followed { path, text, below })
    }

    fn module(&self, path: &Path, text: Arc<str>, parse: bool) -> Module {
        let resolved = self.resolved(path);
        let names = self.packages.names(&resolved, &self.roots);
        let init = path.file_name().is_some_and(|name| name == "__init__.py");
        let name = format!("{}{}", names[0], if init { ".__init__" } else { "" });
        let source = Arc::new(Indexed::new(Arc::clone(&text), &name, self.version));
        let helpers = (parse && defines_helpers(&text))
            .then(|| source.source().map(|parsed| helpers_of(parsed)))
            .flatten()
            .unwrap_or_default();
        Module {
            text,
            names,
            resolved,
            source,
            helpers,
            project: None,
        }
    }

    fn absolute(&self, path: &Path) -> PathBuf {
        let length = self.flags.cwd.as_os_str().len() + 1 + path.as_os_str().len();
        let mut absolute = PathBuf::with_capacity(length);
        absolute.push(&self.flags.cwd);
        absolute.push(path);
        absolute
    }

    fn resolved(&self, path: &Path) -> PathBuf {
        let absolute = normalized(&self.absolute(path));
        let Some(name) = absolute.parent().and(absolute.file_name()) else {
            return self.files.canonical(&absolute);
        };
        if self.files.is_link(&absolute) {
            return self.files.canonical(&absolute);
        }
        let mut resolved = self.resolved_directory(&absolute);
        resolved.push(name);
        resolved
    }

    fn resolved_directory(&self, path: &Path) -> PathBuf {
        let directory = parent(path);
        let mut known = self.resolved.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = known.get(directory) {
            return found.clone();
        }
        let found = self.files.canonical(directory);
        known.insert(directory.to_path_buf(), found.clone());
        found
    }

    fn kind(&self, path: &Path) -> Option<Kind> {
        let path = self.absolute(path);
        if let Listing::Entries(_) = self.files.list(&path) {
            return Some(Kind::Dir);
        }
        match self.files.read(&path) {
            Read::Text(_) => Some(Kind::File),
            Read::Missing | Read::Unread => None,
        }
    }

    fn decoded(&self, path: &Path) -> Result<String, String> {
        let Read::Text(mut data) = self.files.read(&self.absolute(path)) else {
            return Err("unreadable".to_string());
        };
        if data.starts_with(b"\xef\xbb\xbf") {
            data.drain(..3);
        }
        match String::from_utf8(data) {
            Ok(text) if text.contains('\r') => Ok(text.replace("\r\n", "\n").replace('\r', "\n")),
            Ok(text) => Ok(text),
            Err(error) => {
                let at = error.utf8_error().valid_up_to();
                let reason = match (error.utf8_error().error_len(), error.as_bytes().get(at)) {
                    (None, _) => "unexpected end of data",
                    (Some(_), Some(0x80..=0xc1 | 0xf5..)) => "invalid start byte",
                    (Some(_), _) => "invalid continuation byte",
                };
                Err(format!("{reason} at byte {at}"))
            }
        }
    }

    fn project_paths(&mut self, paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
        let mut projects: Vec<PathBuf> = Vec::new();
        for path in paths {
            let mut path = path.clone();
            if self.kind(&path) == Some(Kind::File)
                && path.extension().is_none_or(|ext| ext != "py")
            {
                let directory = self
                    .resolved(&path)
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default();
                let mut warn = |warning| self.schemas.warn(warning);
                let loaded = self.flags.load(&directory, &self.discovery, &mut warn)?;
                if let Some(base) = loaded.base {
                    let schema: Vec<String> = ["schema", "migrations"]
                        .iter()
                        .filter_map(|key| loaded.table.get(*key))
                        .flat_map(crate::settings::entries_of)
                        .collect();
                    let (schema, _) = project::schema_files(&schema, &base, &self.files)
                        .map_err(|error| error.to_string())?;
                    let resolved = self.resolved(&path);
                    let owned = self.resolved(Path::new(&loaded.label)) == resolved
                        || schema
                            .iter()
                            .any(|file| self.files.canonical(file) == resolved);
                    if owned {
                        path =
                            base.strip_prefix(&self.flags.cwd)
                                .map_or(base.clone(), |relative| {
                                    match relative.as_os_str().is_empty() {
                                        true => PathBuf::from("."),
                                        false => relative.to_path_buf(),
                                    }
                                });
                    }
                }
            }
            if !projects.contains(&path) {
                projects.push(path);
            }
        }
        Ok(projects)
    }

    fn collect(&self, force_exclude: bool) -> Result<Vec<PathBuf>, String> {
        let mut found: Vec<PathBuf> = Vec::new();
        for path in &self.paths {
            let kind = self.kind(path);
            if kind.is_some()
                && force_exclude
                && self
                    .discovery
                    .is_excluded(path)
                    .map_err(|error| error.to_string())?
            {
                continue;
            }
            match kind {
                Some(Kind::File) if path.extension().is_some_and(|ext| ext == "py") => {
                    found.push(path.clone());
                }
                Some(Kind::File) => {}
                Some(_) => {
                    let walked = pool()
                        .install(|| walk(&self.discovery, path))
                        .map_err(|error| error.to_string())?;
                    found.extend(walked);
                }
                None => return Err(format!("path does not exist: {}", path.display())),
            }
        }
        let mut seen = HashSet::new();
        found.retain(|path| seen.insert(path.clone()));
        Ok(found)
    }

    fn directories(&self) -> Vec<PathBuf> {
        let mut directories: Vec<&Path> = self
            .paths
            .iter()
            .map(|path| match self.kind(path) {
                Some(Kind::Dir) => path.as_path(),
                _ => parent(path),
            })
            .collect();
        directories.extend(self.order.iter().map(|path| parent(path)));
        let mut seen = HashSet::new();
        directories.retain(|directory| seen.insert(*directory));
        directories.into_iter().map(Path::to_path_buf).collect()
    }

    /// The schemas of the configurations under the paths, one per database that has schema
    /// files, each configuration once.
    pub fn schema_sources(&mut self) -> Result<Vec<SchemaSource>, String> {
        let mut known: Vec<Arc<Directory>> = Vec::new();
        let mut sources = Vec::new();
        for directory in self.directories() {
            let all = self.directory(&directory.join("_"))?;
            if known.iter().any(|seen| Arc::ptr_eq(seen, &all)) {
                continue;
            }
            for (database, settings) in all.named() {
                if settings.schema_files.is_empty() {
                    continue;
                }
                let routed = |files: &[PathBuf]| {
                    (files.iter())
                        .map(|file| all.schema_file(settings, file, &self.discovery))
                        .collect()
                };
                sources.push(SchemaSource {
                    directory: directory.clone(),
                    database: database.to_string(),
                    settings: Arc::clone(settings),
                    files: routed(&settings.schema_files),
                    migrations: routed(&settings.migration_files),
                });
            }
            known.push(all);
        }
        Ok(sources)
    }

    fn schema_checks(&mut self, only: Option<&Path>) -> Result<Vec<CheckedSchema>, String> {
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        for source in self.schema_sources()? {
            let settings = &source.settings;
            let loads = |only: &Path| {
                let mut files = settings.schema_files.iter();
                files.any(|path| self.files.canonical(path) == only)
            };
            if settings.dialect != "postgres"
                || only.is_some_and(|only| !loads(only))
                || !seen.insert(settings.schema_files.clone())
            {
                continue;
            }
            let texts: Option<Vec<Arc<str>>> = (settings.schema_files.iter())
                .map(|path| self.files.text(path).map(Arc::from))
                .collect();
            let loaded = |texts: &Vec<Arc<str>>| {
                let read: Vec<_> = texts.iter().map(|text| up_sections(text)).collect();
                Some(&*read.join("\n")) == settings.schema_sql.as_deref()
            };
            let (Some(schema), Some(texts)) = (&settings.schema, texts.filter(loaded)) else {
                continue;
            };
            let rules: Vec<_> = (source.files.iter())
                .map(|settings| Checker::of(settings, None).rules)
                .collect();
            let files: Vec<(&str, &_)> = texts.iter().map(|text| &**text).zip(&rules).collect();
            let checked = sqlty_python::migrations::check_schema(schema, &files);
            for ((path, text), diagnostics) in settings.schema_files.iter().zip(&texts).zip(checked)
            {
                found.push((self.files.canonical(path), diagnostics, Arc::clone(text)));
            }
        }
        Ok(found)
    }

    /// The schema checks of the PostgreSQL schema files under the paths, relative to the
    /// current directory when under it, sorted: `(path, diagnostics, text)`.
    pub fn schema_diagnostics(&mut self) -> Result<Vec<CheckedSchema>, String> {
        let roots: Vec<PathBuf> = self.paths.iter().map(|path| self.resolved(path)).collect();
        let cwd = self.files.canonical(&self.flags.cwd);
        let mut found: Vec<_> = self
            .schema_checks(None)?
            .into_iter()
            .filter(|(path, ..)| roots.iter().any(|root| path.starts_with(root)))
            .map(|(path, diagnostics, text)| {
                let shown = path
                    .strip_prefix(&cwd)
                    .map_or_else(|_| path.clone(), Path::to_path_buf);
                (shown, diagnostics, text)
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.dedup_by(|a, b| a.0 == b.0);
        Ok(found)
    }

    /// The databases of the configuration of the directory of `path`, each with its
    /// settings: the project's own first, under [`analyzer::DEFAULT`].
    pub fn databases(&mut self, path: &Path) -> Result<Vec<(String, Arc<FileSettings>)>, String> {
        let all = self.directory(path)?;
        let named = all.named();
        Ok(named
            .map(|(name, settings)| (name.to_string(), Arc::clone(settings)))
            .collect())
    }

    /// The settings of the database `name` of the configuration of the directory of
    /// `path`, `None` when it has no such database.
    pub fn database(
        &mut self,
        path: &Path,
        name: &str,
    ) -> Result<Option<Arc<FileSettings>>, String> {
        let mut all = self.databases(path)?.into_iter();
        Ok(all
            .find(|(database, _)| database == name)
            .map(|(_, settings)| settings))
    }

    /// The `.sql` files of named queries under the paths: those a `queries` key of their
    /// projects matches, relative to the current directory when under it, sorted.
    pub fn query_files(&mut self) -> Result<Vec<PathBuf>, String> {
        let directories = self.directories();
        let roots: Vec<PathBuf> = self.paths.iter().map(|path| self.resolved(path)).collect();
        let mut found = BTreeSet::new();
        for directory in directories {
            let all = self.directory(&directory.join("_"))?;
            for (_, settings) in all.named() {
                let Some(base) = &settings.base else { continue };
                if settings.queries.is_empty() {
                    continue;
                }
                let (files, empty) = project::schema_files(&settings.queries, base, &self.files)
                    .map_err(|error| error.to_string())?;
                for entry in empty {
                    self.schemas
                        .warn(format!("Schema pattern matches no files: {entry}"));
                }
                for file in files {
                    let resolved = self.files.canonical(&file);
                    let under = roots.iter().any(|root| resolved.starts_with(root));
                    if file.extension().is_some_and(|ext| ext == "sql") && under {
                        let cwd = self.files.canonical(&self.flags.cwd);
                        found.insert(
                            resolved
                                .strip_prefix(&cwd)
                                .map_or_else(|_| file.clone(), Path::to_path_buf),
                        );
                    }
                }
            }
        }
        Ok(found.into_iter().collect())
    }

    fn index(&mut self) -> Arc<HelperIndex> {
        let index = self
            .index
            .clone()
            .unwrap_or_else(|| self.built_index(self.order.iter().chain(&self.followed)));
        self.index = Some(Arc::clone(&index));
        index
    }

    fn forget_index(&mut self) {
        self.index = None;
        self.scoped.clear();
        self.folders = None;
        self.overlays.clear();
        self.projects = None;
        self.shared = None;
    }

    fn project_index(&mut self, base: Option<&Path>) -> Arc<HelperIndex> {
        let index = self.index();
        let key = base.map(Path::to_path_buf);
        if let Some(found) = self.scoped.get(&key) {
            return Arc::clone(found);
        }
        let (common, projects) = self.projects.take().unwrap_or_else(|| self.projects());
        let inside: Vec<&Vec<PathBuf>> = base
            .map(|base| related(&projects, base).map(|(_, paths)| paths).collect())
            .unwrap_or_default();
        let index = match base.is_none() || inside.len() == projects.len() {
            true => index,
            false => {
                let under = (self.shared.take())
                    .unwrap_or_else(|| self.indexed(common.iter()).build_over(None, &index));
                self.shared = Some(Arc::clone(&under));
                self.indexed(inside.into_iter().flatten())
                    .build_over(Some(under), &index)
            }
        };
        self.projects = Some((common, projects));
        self.scoped.insert(key, Arc::clone(&index));
        index
    }

    fn projects(&self) -> Projects {
        let mut projects = ProjectPaths::new();
        for path in self.order.iter().chain(&self.followed) {
            let project = (self.modules.get(path)).and_then(|module| module.project.clone());
            projects.entry(project).or_default().push(path.clone());
        }
        let shared: Vec<Option<PathBuf>> = (projects.keys())
            .filter(|base| {
                base.as_deref()
                    .is_none_or(|base| related(&projects, base).count() == projects.len())
            })
            .cloned()
            .collect();
        let common = (shared.iter())
            .flat_map(|base| projects.remove(base).unwrap_or_default())
            .collect();
        (common, projects)
    }

    fn built_index<'a>(&self, paths: impl Iterator<Item = &'a PathBuf>) -> Arc<HelperIndex> {
        self.indexed(paths).build()
    }

    fn indexed<'a>(&self, paths: impl Iterator<Item = &'a PathBuf>) -> Builder {
        let mut builder = Builder::new(self.version);
        for path in paths {
            let module = &self.modules[path];
            let source = &module.source;
            for name in self.shared_names(module) {
                builder.add_found(name, Arc::clone(source), &module.helpers);
            }
        }
        builder
    }

    fn module_at(&self, path: &Path) -> Option<&Module> {
        let relative = || path.strip_prefix(&self.flags.cwd).ok();
        (self.modules.get(path)).or_else(|| self.modules.get(relative()?))
    }

    fn folder<'m>(&self, module: &'m Module) -> Option<&'m Path> {
        let folder = parent(&module.resolved);
        let below = folder.strip_prefix(self.home_of(module)).ok();
        let shared = matches!(below.and_then(Path::to_str), Some("" | "src"))
            || self.packages.packages(folder).next().is_some();
        (!shared).then_some(folder)
    }

    fn search_path(&self, module: &Module) -> [PathBuf; 2] {
        let home = self.home_of(module);
        [home.to_path_buf(), home.join("src")]
    }

    fn home_of<'m>(&'m self, module: &'m Module) -> &'m Path {
        module.project.as_deref().unwrap_or(&self.home)
    }

    fn shared_names<'m>(&self, module: &'m Module) -> &'m [String] {
        let local = usize::from(self.folder(module).is_some());
        module.names.get(local..).unwrap_or_default()
    }

    fn folders(&self) -> Folders {
        let mut folders = Folders::new();
        let modules: Vec<(&PathBuf, &Module)> = (self.order.iter().chain(&self.followed))
            .filter_map(|path| Some((path, self.modules.get(path)?)))
            .collect();
        let mut scripts: HashMap<&Path, project::Script> = HashMap::new();
        for (path, module) in &modules {
            if let (Some(folder), Some(name)) = (self.folder(module), module.names.first()) {
                scripts.entry(folder).or_insert_with(|| {
                    let version = module.source.version();
                    (self.packages).script(folder, &self.search_path(module), version)
                });
                folders
                    .entry(folder.to_path_buf())
                    .or_default()
                    .push((name.clone(), (*path).clone()));
            }
        }
        for (path, module) in modules {
            for folder in parent(&module.resolved).ancestors().skip(1) {
                let Some(script) = scripts.get_mut(folder) else {
                    continue;
                };
                let name = script.name(&module.resolved);
                let named = folders.entry(folder.to_path_buf()).or_default();
                named.extend(name.map(|name| (name, path.clone())));
            }
        }
        folders
    }

    fn updated(
        &mut self,
        path: &Path,
        text: &str,
        settings: &FileSettings,
    ) -> (Arc<HelperIndex>, Option<Arc<Source>>) {
        self.update(path, text);
        let helpers = self.module_helpers(path, settings);
        let parsed = self.modules.get(path).and_then(Module::parsed);
        (helpers, parsed)
    }

    /// The module names of `path` the project-wide index holds: all but the bare stem of a
    /// module of a folder without `__init__.py`, which only that folder sees.
    pub fn shared_names_of(&self, path: &Path) -> Option<&[String]> {
        Some(self.shared_names(self.modules.get(path)?))
    }

    /// The dotted path each script folder above a module imports it by, by module and folder,
    /// written like the module's own path.
    pub fn nested_names(&self) -> BTreeMap<PathBuf, BTreeMap<PathBuf, String>> {
        let mut found: BTreeMap<PathBuf, BTreeMap<PathBuf, String>> = BTreeMap::new();
        for (folder, named) in self.folders() {
            for (name, path) in named {
                let resolved = self.modules.get(&path).map(|module| &module.resolved);
                let up = resolved.and_then(|path| path.ancestors().position(|at| at == folder));
                let up = up.filter(|up| *up > 1);
                if let Some(above) = up.and_then(|up| path.ancestors().nth(up)) {
                    let above = above.to_path_buf();
                    found.entry(path).or_default().insert(above, name);
                }
            }
        }
        found
    }

    /// [`Workspace::helpers`] as the module at `path` sees them: with the modules of its
    /// folder by bare stem, and those below it by dotted path, when it is in a folder without
    /// `__init__.py`.
    pub fn module_helpers(&mut self, path: &Path, settings: &FileSettings) -> Arc<HelperIndex> {
        let index = self.helpers(settings);
        self.folder_helpers(path, index)
    }

    fn folder_helpers(&mut self, path: &Path, index: Arc<HelperIndex>) -> Arc<HelperIndex> {
        let Some(folder) = self.module_at(path).and_then(|module| self.folder(module)) else {
            return index;
        };
        let folder = folder.to_path_buf();
        if let Some((_, found)) =
            (self.overlays.get(&folder)).filter(|(under, _)| Arc::ptr_eq(under, &index))
        {
            return Arc::clone(found);
        }
        let folders = self.folders.take().unwrap_or_else(|| self.folders());
        let mut builder = index.overlay();
        let named = folders.get(&folder).into_iter().flatten();
        for (name, module) in named.filter_map(|(name, path)| Some((name, self.modules.get(path)?)))
        {
            builder.add_found(name, module.source.renamed(name), &module.helpers);
        }
        self.folders = Some(folders);
        let overlay = builder.build();
        self.overlays.insert(folder, (index, Arc::clone(&overlay)));
        overlay
    }

    /// The helpers of the read modules, with the `functions` of `settings` registered;
    /// built once per set of `functions` until a module changes.
    pub fn helpers(&mut self, settings: &FileSettings) -> Arc<HelperIndex> {
        let index = self.project_index(settings.base.as_deref());
        if settings.functions.is_empty() {
            return index;
        }
        let key = (settings.functions.clone(), settings.base.clone());
        if let Some(found) = self.configured.get(&key) {
            return Arc::clone(found);
        }
        let resolved: Vec<PathBuf> = self
            .order
            .iter()
            .map(|path| self.modules[path].resolved.clone())
            .collect();
        let checked = self
            .packages
            .checked_roots(&self.paths, &resolved, &self.flags.cwd);
        let base = settings
            .base
            .as_deref()
            .map(|base| self.files.canonical(base));
        let roots = helper_roots(base.as_deref(), &checked, &self.extra_roots);
        let files = self.files.clone();
        let read = move |path: &Path| files.text(path);
        let mut forked = index.fork();
        for function in &settings.functions {
            let roots = Roots {
                paths: &roots,
                read: &read,
            };
            let row = function.row.as_deref();
            forked.register(
                &function.import_path,
                &function.query,
                row,
                roots,
                function.database.as_deref(),
            );
        }
        let forked = pool().install(|| forked.build());
        self.configured.insert(key, Arc::clone(&forked));
        forked
    }

    fn place_at(&mut self, resolved: &Path) -> Place {
        self.directory_at(parent(resolved))
            .map_or((self.version, None), |directory| place(&directory))
    }

    fn directory(&mut self, path: &Path) -> Result<Arc<Directory>, String> {
        let resolved = self.resolved(path);
        self.directory_at(parent(&resolved))
    }

    fn directory_at(&mut self, directory: &Path) -> Result<Arc<Directory>, String> {
        if !self.directories.contains_key(directory) {
            let made = pool().install(|| self.load_directory(directory));
            self.directories.insert(directory.to_path_buf(), made);
        }
        self.directories[directory].clone()
    }

    fn load_directory(&self, directory: &Path) -> Result<Arc<Directory>, String> {
        let mut warn = |warning| self.schemas.warn(warning);
        let loaded = self.flags.load(directory, &self.discovery, &mut warn)?;
        let key = (
            loaded.label.clone(),
            loaded.base.clone(),
            loaded.table.clone(),
        );
        let configs = || self.configs.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, made)) = configs().iter().find(|(known, _)| *known == key) {
            return made.clone();
        }
        let made = Directory::new(
            loaded,
            &self.flags,
            &self.files,
            &self.schemas,
            self.version,
        )
        .map(Arc::new);
        configs().push((key, made.clone()));
        made
    }

    fn directories_of(&self, paths: &[PathBuf]) -> Vec<(PathBuf, Result<Arc<Directory>, String>)> {
        let (mut written, mut seen) = (HashSet::new(), HashSet::new());
        paths
            .iter()
            .filter(|path| written.insert(path.parent()))
            .map(|path| self.resolved_directory(&normalized(&self.absolute(path))))
            .filter(|directory| seen.insert(directory.clone()))
            .map(|directory| {
                let made = self.load_directory(&directory);
                (directory, made)
            })
            .collect()
    }

    /// The settings of the file at `path`.
    pub fn settings(&mut self, path: &Path) -> Result<Arc<FileSettings>, String> {
        let resolved = self.resolved(path);
        self.settings_at(&resolved)
    }

    fn settings_at(&mut self, resolved: &Path) -> Result<Arc<FileSettings>, String> {
        let directory = self.directory_at(parent(resolved))?;
        Ok(directory.file(resolved))
    }

    /// The diagnostics of every module, in order, on all cores, without the
    /// `redundant-optional` reports another module's query refutes.
    pub fn check_all(&mut self) -> Result<Vec<Vec<Diagnostic>>, String> {
        let work = self.prepared()?;
        self.check_prepared(&work);
        let whole = self.whole;
        let found: Vec<&Found> = (work.iter())
            .map(|(path, ..)| &*self.checked[path])
            .collect();
        let needed: HashSet<_> = found.iter().flat_map(|found| &found.needed).collect();
        Ok(found
            .into_iter()
            .map(|found| {
                (found.diagnostics.iter())
                    .filter(|reported| {
                        (reported.redundant.as_ref())
                            .is_none_or(|key| whole && !needed.contains(key))
                    })
                    .map(|reported| reported.diagnostic.clone())
                    .collect()
            })
            .collect())
    }

    fn check_prepared(&mut self, work: &[Prepared]) {
        let checked = &self.checked;
        let fresh: Vec<_> = pool().install(|| {
            work.par_iter()
                .with_max_len(1)
                .filter(|(path, ..)| !checked.contains_key(path))
                .map(|(path, settings, helpers)| {
                    stacker::maybe_grow(STACK_RED_ZONE, STACK_SEGMENT, || {
                        let module = &self.modules[path];
                        let checker = Checker::of(settings, Some(helpers));
                        let parsed = module.parsed();
                        let name = parsed.as_ref().and_then(|parsed| parsed.module.clone());
                        let found =
                            check_module(&module.text, parsed.as_ref(), name.as_deref(), &checker);
                        (path.clone(), Arc::new(found))
                    })
                })
                .collect()
        });
        self.checked.extend(fresh);
    }

    fn needed_elsewhere(
        &mut self,
        path: &Path,
        owners: BTreeSet<Option<String>>,
    ) -> Result<&HashSet<FieldKey>, String> {
        let kept = (self.elsewhere.take())
            .filter(|elsewhere| elsewhere.path == path && elsewhere.owners == owners);
        let elsewhere = match kept {
            Some(elsewhere) => elsewhere,
            None => Elsewhere {
                path: path.to_path_buf(),
                needed: self.needed_by_readers(path, &owners)?,
                owners,
            },
        };
        Ok(&self.elsewhere.insert(elsewhere).needed)
    }

    fn needed_by_readers(
        &mut self,
        path: &Path,
        owners: &BTreeSet<Option<String>>,
    ) -> Result<HashSet<FieldKey>, String> {
        let owns = |module: &Module| {
            (owners.iter().flatten())
                .any(|owner| module.names.contains(owner) || nested_as(module, owner))
        };
        let (mut read, others): (Vec<&PathBuf>, Vec<&PathBuf>) =
            (self.order.iter()).partition(|path| self.modules.get(*path).is_some_and(owns));
        let owning: Vec<&Module> = (read.iter())
            .filter_map(|path| self.modules.get(*path))
            .collect();
        let readers = self.readers(&owning, others.clone());
        read.extend(
            readers
                .as_ref()
                .map_or(others, |found| found.iter().collect()),
        );
        let read: Vec<PathBuf> = (read.into_iter())
            .filter(|other| *other != path && !self.excluded(other))
            .cloned()
            .collect();
        let work = self.prepared_of(&read)?;
        self.check_prepared(&work);
        Ok((read.iter())
            .filter_map(|path| self.checked.get(path))
            .flat_map(|found| &found.needed)
            .filter(|(owner, ..)| owners.contains(owner))
            .cloned()
            .collect())
    }

    /// The text `sqlty check --fix` writes of every module, in order, on all cores.
    pub fn fix_all(&mut self) -> Result<Vec<String>, String> {
        let work = self.prepared()?;
        pool().install(|| {
            work.par_iter()
                .with_max_len(1)
                .map(|(path, settings, helpers)| {
                    stacker::maybe_grow(STACK_RED_ZONE, STACK_SEGMENT, || {
                        let module = &self.modules[path];
                        let checker = Checker::of(settings, Some(helpers));
                        let parsed = module.parsed();
                        let name = parsed.as_ref().and_then(|parsed| parsed.module.clone());
                        Ok(module::fix(
                            &module.text,
                            parsed.as_deref(),
                            name.as_deref(),
                            &checker,
                            settings,
                        ))
                    })
                })
                .collect()
        })
    }

    /// The text `sqlty rewrite` writes of every module, in order, on all cores. The modules a
    /// module imports are read only when one marks a t-string, whose fields they may type.
    pub fn rewrite_all(&mut self) -> Result<Vec<String>, String> {
        let mut modules = self.order.iter().filter_map(|path| self.modules.get(path));
        let helpers = match modules.any(|module| may_mark(&module.text)) {
            true => self.type_helpers()?,
            false => vec![None; self.order.len()],
        };
        let mut work = Vec::with_capacity(helpers.len());
        for (path, helpers) in self.order.clone().into_iter().zip(helpers) {
            let settings = self.settings(&path)?;
            work.push((path, settings, helpers));
        }
        let rewritten = par_map(&work, |(path, settings, helpers)| {
            let module = (self.modules.get(path)).ok_or_else(|| path.display().to_string())?;
            let checker = Checker::of(settings, helpers.as_deref());
            let name = Some(module.source.name());
            Ok(module::rewrite(&module.text, &checker, settings, name))
        });
        rewritten.into_iter().collect()
    }

    fn type_helpers(&mut self) -> Result<Vec<Option<Arc<HelperIndex>>>, String> {
        if !self.parse {
            self.parse = true;
            self.refollow();
        }
        let prepared = self.prepared()?.into_iter();
        Ok(prepared.map(|(.., helpers)| Some(helpers)).collect())
    }

    /// [`module::statistics`] of every module, in order, on all cores.
    pub fn statistics_all(
        &mut self,
    ) -> Result<Vec<std::collections::HashMap<&'static str, usize>>, String> {
        let work = self.prepared()?;
        pool().install(|| {
            work.par_iter()
                .with_max_len(1)
                .map(|(path, settings, helpers)| {
                    stacker::maybe_grow(STACK_RED_ZONE, STACK_SEGMENT, || {
                        let module = &self.modules[path];
                        let checker = Checker::of(settings, Some(helpers));
                        let parsed = module.parsed();
                        let name = parsed.as_ref().and_then(|parsed| parsed.module.as_deref());
                        Ok(module::statistics(
                            &module.text,
                            parsed.as_deref(),
                            name,
                            &checker,
                        ))
                    })
                })
                .collect()
        })
    }

    /// The inference rules behind the columns of the last query that starts on or before
    /// `line` of the module at `path`, indented, as `sqlty check --explain` prints them.
    pub fn explain(&mut self, path: &Path, line: usize) -> Result<Vec<String>, String> {
        let settings = self.settings(path)?;
        let Some(module) = self.modules.get(path) else {
            return Ok(Vec::new());
        };
        let style = ImportStyle::parse(None).map_err(|error| error.to_string())?;
        let query = checker::query_sites(&module.text, &style, &[])
            .into_iter()
            .rfind(|(start, kind, _)| *kind == SiteKind::Query && *start <= line);
        let Some((_, _, query)) = query else {
            return Ok(Vec::new());
        };
        let columns =
            analyzer::explain_select(&query, settings.dialect, settings.schema.as_deref());
        let mut lines = Vec::new();
        for column in columns.unwrap_or_default() {
            let by = [
                ("type", column.type_rule),
                ("nullability", column.nullability_rule),
            ];
            let mut rules: Vec<_> = by.iter().filter_map(|(_, rule)| *rule).collect();
            rules.sort_by_key(|rule| rule.id);
            rules.dedup();
            for rule in rules {
                let parts: Vec<&str> = by
                    .iter()
                    .filter(|(_, other)| *other == Some(rule))
                    .map(|(part, _)| *part)
                    .collect();
                lines.push(format!(
                    "  {}: {} by inference rule {}",
                    column.name,
                    parts.join(" and "),
                    rule.id
                ));
                lines.push(format!("    {}", rule.reasoning));
                lines.push(format!("    Reference: {}", rule.reference));
                lines.extend(rule.docs().map(|docs| format!("    Documentation: {docs}")));
            }
        }
        Ok(lines)
    }

    fn prepared(&mut self) -> Result<Vec<Prepared>, String> {
        self.prepared_of(&self.order.clone())
    }

    fn prepared_of(&mut self, paths: &[PathBuf]) -> Result<Vec<Prepared>, String> {
        let unread: Vec<PathBuf> = (paths.iter())
            .map(|path| parent(&self.modules[path].resolved))
            .filter(|directory| !self.directories.contains_key(*directory))
            .map(Path::to_path_buf)
            .collect();
        for directory in unread {
            let _ = self.directory_at(&directory);
        }
        let this = &*self;
        let (index, found) = pool().install(|| {
            rayon::join(
                || {
                    this.index.clone().unwrap_or_else(|| {
                        this.built_index(this.order.iter().chain(&this.followed))
                    })
                },
                || {
                    paths
                        .par_iter()
                        .map(|path| {
                            let resolved = &this.modules[path].resolved;
                            let directory = this.directories[parent(resolved)].clone();
                            let settings = directory.map(|directory| directory.file(resolved));
                            (path.clone(), settings)
                        })
                        .collect::<Vec<_>>()
                },
            )
        });
        self.index = Some(index);
        let mut helpers: HashMap<*const FileSettings, Arc<HelperIndex>> = HashMap::new();
        found
            .into_iter()
            .map(|(path, settings)| {
                let settings = settings?;
                let helpers = match helpers.get(&Arc::as_ptr(&settings)) {
                    Some(found) => Arc::clone(found),
                    None => {
                        let found = self.helpers(&settings);
                        helpers.insert(Arc::as_ptr(&settings), Arc::clone(&found));
                        found
                    }
                };
                let helpers = self.folder_helpers(&path, helpers);
                Ok((path, settings, helpers))
            })
            .collect()
    }

    /// The diagnostics of `text`, the buffer of `path`: a Python module, without the
    /// `redundant-optional` reports another module's query refutes, or a `.sql` file of
    /// named queries or of a schema while it is saved (any other has none).
    pub fn check(&mut self, path: &Path, text: &str) -> Result<Vec<Diagnostic>, String> {
        let settings = self.settings(path)?;
        if path.extension().is_some_and(|extension| extension == "sql") {
            let mut found = self.check_queries(path, text)?;
            let resolved = self.resolved(path);
            let schema = self.schema_checks(Some(&resolved))?;
            let schema = schema.into_iter().find(|(file, ..)| *file == resolved);
            if let Some((_, diagnostics, _)) = schema.filter(|(.., checked)| **checked == *text) {
                found.extend(diagnostics);
            }
            return Ok(found);
        }
        let (helpers, parsed) = self.updated(path, text, &settings);
        let checker = Checker::of(&settings, Some(&helpers));
        let name = parsed.as_ref().and_then(|parsed| parsed.module.clone());
        let found = check_module(text, parsed.as_ref(), name.as_deref(), &checker);
        let own = found.needed;
        let mut diagnostics = found.diagnostics;
        diagnostics
            .retain(|reported| (reported.redundant.as_ref()).is_none_or(|key| !own.contains(key)));
        let owners: BTreeSet<_> = (diagnostics.iter())
            .filter_map(|reported| Some(reported.redundant.as_ref()?.0.clone()))
            .collect();
        let none = HashSet::new();
        let needed = match owners.is_empty() {
            true => &none,
            false => self.needed_elsewhere(path, owners)?,
        };
        Ok(diagnostics
            .into_iter()
            .filter(|reported| {
                (reported.redundant.as_ref()).is_none_or(|key| !needed.contains(key))
            })
            .map(|reported| reported.diagnostic)
            .collect())
    }

    /// The diagnostics of the `.sql` file of named queries at `path`, or none when its
    /// project's `queries` do not name it.
    pub fn check_queries(&mut self, path: &Path, text: &str) -> Result<Vec<Diagnostic>, String> {
        let settings = self.settings(path)?;
        if !self.names_query_file(path, &settings) {
            return Ok(Vec::new());
        }
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(module::check_queries(text, &name, &settings))
    }

    /// `name(params) -> row` of each named query of the `.sql` file `path`, as
    /// `sqlty check -v` prints them.
    pub fn query_types(&mut self, path: &Path, text: &str) -> Result<Vec<String>, String> {
        let settings = self.settings(path)?;
        let format = settings.query_format;
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (dialect, schema) = (settings.dialect, settings.schema.as_deref());
        Ok(queries::split(text, format, &name)
            .into_iter()
            .map(|query| {
                let sql = &query.sql;
                let (routed, routed_schema) = analyzer::route(sql, dialect, schema);
                let parsed = analyzer::parse(sql, routed);
                let analysis = parsed.analyze_with_params(sql, routed_schema);
                let row = analysis
                    .columns
                    .as_deref()
                    .and_then(analyzer::row_type)
                    .or_else(|| {
                        let rows = if routed == dialect {
                            parsed.returns_rows()
                        } else {
                            analyzer::returns_rows(sql, dialect)
                        };
                        rows.then(|| "unknown".to_string())
                    });
                let mut params = analysis.params.unwrap_or_default();
                params.sort_by_key(|param| param.index);
                let listed: Vec<String> = params
                    .iter()
                    .map(|param| {
                        let spelled = match &param.name {
                            Some(name) => query
                                .renames
                                .iter()
                                .find(|(renamed, _)| renamed == name)
                                .map_or_else(|| name.clone(), |(_, original)| original.clone()),
                            None => format!("${}", param.index),
                        };
                        let python_type = param.python_type.as_deref().unwrap_or("Any");
                        let listed = query
                            .slices
                            .iter()
                            .any(|slice| slice.in_list && param.name.as_ref() == Some(&slice.name));
                        match listed {
                            true => format!("{spelled}: list[{python_type}]"),
                            false => format!("{spelled}: {python_type}"),
                        }
                    })
                    .collect();
                let row = row.unwrap_or_else(|| "None".to_string());
                format!("{}({}) -> {row}", query.name, listed.join(", "))
            })
            .collect())
    }

    /// `text` as `sqlty check --fix` writes it.
    pub fn fix(&mut self, path: &Path, text: &str) -> Result<String, String> {
        if path.extension().is_some_and(|ext| ext == "sql") {
            let found = self.check_queries(path, text)?;
            let edits = found.into_iter().flat_map(|diagnostic| diagnostic.fix);
            return Ok(apply_edits(text, edits.collect()).0);
        }
        let settings = self.settings(path)?;
        let (helpers, parsed) = self.updated(path, text, &settings);
        let checker = Checker::of(&settings, Some(&helpers));
        let name = parsed.as_ref().and_then(|parsed| parsed.module.clone());
        Ok(module::fix(
            text,
            parsed.as_deref(),
            name.as_deref(),
            &checker,
            &settings,
        ))
    }

    /// `text` as `sqlty rewrite` writes it.
    pub fn rewrite(&mut self, path: &Path, text: &str) -> Result<String, String> {
        let settings = self.settings(path)?;
        if !may_mark(text) {
            let checker = Checker::of(&settings, None);
            return Ok(module::rewrite(text, &checker, &settings, None));
        }
        let (helpers, parsed) = self.updated(path, text, &settings);
        let name = parsed.as_ref().and_then(|parsed| parsed.module.as_deref());
        let checker = Checker::of(&settings, Some(&helpers));
        Ok(module::rewrite(text, &checker, &settings, name))
    }

    /// `text` as `sqlty strip` writes it.
    pub fn strip(&mut self, path: &Path, text: &str) -> Result<String, String> {
        let settings = self.settings(path)?;
        Ok(module::strip(text, &Checker::of(&settings, None)))
    }

    /// `text` as `sqlty format` writes it.
    pub fn format(&mut self, path: &Path, text: &str) -> Result<String, String> {
        let settings = self.settings(path)?;
        Ok(module::format(text, &Checker::of(&settings, None)))
    }

    /// What completion reads of the buffer [`Workspace::check`] last read for `path`.
    /// A `.sql` file gets it only when the project's `queries` name it; a TypeScript or
    /// JavaScript file needs no check first.
    pub fn completion(&mut self, path: &Path) -> Option<Completion> {
        let settings = self.settings(path).ok()?;
        let (helper_starts, query_format) = if path.extension().is_some_and(|ext| ext == "sql") {
            self.names_query_file(path, &settings)
                .then_some((Vec::new(), Some(settings.query_format)))?
        } else if path
            .extension()
            .is_some_and(|ext| SCRIPTS.iter().any(|script| ext == *script))
        {
            (Vec::new(), None)
        } else {
            let helpers = self.module_helpers(path, &settings);
            let module = self.modules.get(path)?;
            let checker = Checker::of(&settings, Some(&helpers));
            let starts = match &module.parsed() {
                Some(parsed) => module::helper_starts(parsed, parsed.module.as_deref(), &checker),
                None => Vec::new(),
            };
            (starts, None)
        };
        let schema_files = (settings.schema_files.iter())
            .map(|path| self.files.canonical(path))
            .zip(settings.schema_starts.iter().copied())
            .collect();
        Some(Completion {
            schema: settings.schema.clone(),
            dialect: settings.dialect,
            import_style: settings.import_style.clone(),
            helper_starts,
            schema_sql: settings.schema_sql.clone(),
            schema_files,
            query_format,
        })
    }

    fn names_query_file(&self, path: &Path, settings: &FileSettings) -> bool {
        let resolved = self.resolved(path);
        settings.base.as_ref().is_some_and(|base| {
            project::names_query_file(
                path,
                &resolved,
                &self.files.canonical(base),
                &settings.queries,
            )
        })
    }
}

fn walk(discovery: &Discovery, root: &Path) -> Result<Vec<PathBuf>, FindError> {
    fn visit(discovery: &Discovery, directory: &Path) -> Result<Vec<PathBuf>, FindError> {
        let (mut files, directories) = discovery.entries(directory)?;
        let nested: Vec<_> = directories
            .par_iter()
            .map(|directory| visit(discovery, directory))
            .collect();
        for walked in nested {
            files.extend(walked?);
        }
        Ok(files)
    }
    let mut found: Vec<PathBuf> = visit(discovery, root)?
        .into_par_iter()
        .map(|path| {
            let mut found = PathBuf::with_capacity(path.as_os_str().len());
            found.extend(
                path.components()
                    .filter(|part| *part != std::path::Component::CurDir),
            );
            found
        })
        .collect();
    found.par_sort();
    Ok(found)
}

fn reached(module: &Module, words: &mut HashSet<String>, packages: &mut Vec<PathBuf>) {
    if module.resolved.ends_with("__init__.py") {
        packages.push(parent(&module.resolved).to_path_buf());
    }
    for name in &module.names {
        let mut parts = name.rsplit('.').filter(|part| *part != "__init__");
        words.extend(parts.next().map(str::to_string));
    }
}

fn nested_as(module: &Module, name: &str) -> bool {
    let nested = name.strip_suffix(".__init__").unwrap_or(name);
    let file = match module.resolved.ends_with("__init__.py") {
        true => parent(&module.resolved).to_path_buf(),
        false => module.resolved.with_extension(""),
    };
    nested.contains('.') && file.ends_with(nested.replace('.', "/"))
}

fn parent(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new(""))
}

fn related<'p>(
    projects: &'p ProjectPaths,
    base: &'p Path,
) -> impl Iterator<Item = (&'p Option<PathBuf>, &'p Vec<PathBuf>)> {
    let below = (projects.range(Some(base.to_path_buf())..))
        .take_while(move |(project, _)| project.as_deref().is_some_and(|p| p.starts_with(base)));
    let above = (base.ancestors().skip(1))
        .filter_map(|above| projects.get_key_value(&Some(above.to_path_buf())));
    below.chain(above)
}

fn within(base: &Path, project: Option<&Path>) -> bool {
    project.is_none_or(|project| project.starts_with(base) || base.starts_with(project))
}

fn place(directory: &Directory) -> Place {
    let project = directory.base().map(Path::to_path_buf);
    (directory.version(), project)
}

fn imported(module: &Indexed) -> Vec<String> {
    let Some(source) = module.source() else {
        return Vec::new();
    };
    let (functions, modules) = source.targets();
    let dotted = (modules.values()).chain(functions.values().map(|(base, _)| base));
    let mut found: Vec<String> = Vec::new();
    for name in dotted {
        let mut prefix = String::new();
        for part in name.split('.').filter(|part| !part.is_empty()) {
            if !prefix.is_empty() {
                prefix.push('.');
            }
            prefix.push_str(part);
            found.push(prefix.clone());
        }
    }
    found.sort();
    found.dedup();
    found
}
