//! The modules of the checked paths, as `sqlty._helpers.HelperIndex` holds them: the
//! helpers each defines, and the types and row types other modules import from them. A
//! module is read from its source, never imported.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use rayon::prelude::*;
use regex::Regex;
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef};
use sqlty_sql::analyzer::TypeOverrides;
use sqlty_sql::{pattern, Pattern, Words};

use crate::frozen::Table;
use crate::helper_defs::{
    definitions, helper, index_functions, parameter_names, rank, returned, Helper, Kind,
};
pub use crate::imports::{imports_of, module_of, Functions, Targets};
use crate::returned::Returned;
use crate::types::extract::extract_type_definitions;
use crate::types::info::{Dict, TypeInfo};
use crate::types::pydantic::Known;
use crate::types::stdlib::Version;
use crate::types::symbols::{Index, ModuleTypes, NewTypes, RowType, Source};
use crate::types::ty::Ty;

fn target(source: &Source, dotted: &str) -> Option<(String, String)> {
    let (functions, modules) = source.targets();
    match dotted.rsplit_once('.') {
        None => {
            let (module, name) = functions.get(dotted)?;
            Some((module.to_string(), name.to_string()))
        }
        Some((prefix, name)) => Some((module_of(prefix, modules), name.to_string())),
    }
}

type Typed = (Option<Ty>, usize);

/// The row types of a module, by name.
pub type Defs = Arc<Dict<Arc<TypeInfo>>>;
type Read = HashMap<(PathBuf, String), Option<Arc<Source>>>;

/// Where `register` reads the modules that are not indexed: the roots to look under and
/// how to read the text of a file, as the engine does no I/O.
#[derive(Clone, Copy)]
pub struct Roots<'a> {
    pub paths: &'a [PathBuf],
    pub read: &'a dyn Fn(&Path) -> Option<String>,
}

/// A module of the tree: its text, parsed when another module's lookup first reaches it.
pub struct Module {
    pub text: Arc<str>,
    name: String,
    version: Version,
    parsed: OnceLock<Option<Arc<Source>>>,
    imports_as: OnceLock<bool>,
}

impl Module {
    /// `text` as the module `name`, not parsed yet.
    pub fn new(text: Arc<str>, name: &str, version: Version) -> Self {
        Module {
            text,
            name: name.to_string(),
            version,
            parsed: OnceLock::new(),
            imports_as: OnceLock::new(),
        }
    }

    /// The module of `source`, already parsed.
    pub fn parsed(source: Arc<Source>) -> Self {
        Module {
            text: Arc::clone(&source.text),
            name: source.module.clone().unwrap_or_default(),
            version: source.version,
            parsed: OnceLock::from(Some(source)),
            imports_as: OnceLock::new(),
        }
    }

    /// The module parsed and kept, `None` where Rust does not read it.
    pub fn source(&self) -> Option<&Arc<Source>> {
        self.parsed
            .get_or_init(|| self.parse().map(Arc::new))
            .as_ref()
    }

    /// The module as parsed so far, else parsed for the caller alone.
    pub fn load(&self) -> Option<Arc<Source>> {
        match self.parsed.get() {
            Some(parsed) => parsed.clone(),
            None => self.parse().map(Arc::new),
        }
    }

    /// The Python version the module is read as.
    pub fn version(&self) -> Version {
        self.version
    }

    /// The module name it is read as.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The module as an importer of another folder reads it, by the dotted path `name`, which
    /// its relative imports start from.
    pub fn renamed(self: &Arc<Self>, name: &str) -> Arc<Self> {
        let (own, init) = match self.name.strip_suffix(".__init__") {
            Some(own) => (own, ".__init__"),
            None => (&*self.name, ""),
        };
        if own == name {
            return Arc::clone(self);
        }
        let name = format!("{name}{init}");
        Arc::new(Module::new(Arc::clone(&self.text), &name, self.version))
    }

    /// Whether the module imports a name `as` another, which may alias a helper.
    pub fn imports_as(&self) -> bool {
        *self
            .imports_as
            .get_or_init(|| IMPORT_AS.is_match(&self.text))
    }

    fn parse(&self) -> Option<Source> {
        stacker::maybe_grow(STACK_RED_ZONE, STACK_SEGMENT, || {
            Some(Source::new(Arc::clone(&self.text), self.version)?.named(Some(&self.name)))
        })
    }
}

const STACK_RED_ZONE: usize = 2 << 20;
const STACK_SEGMENT: usize = 16 << 20;

static IMPORT_AS: Pattern =
    pattern!(r"\bimport\b(?:[^\n;#(\\]|\\\r?\n|\((?:[^)#]|#[^\n]*)*)*?\bas\b");

type Sources = HashMap<Arc<str>, Arc<Module>>;

/// The sources of the modules of a checked tree and what is read of them, shared by an
/// index and its forks.
pub struct Tree {
    this: Weak<Tree>,
    sources: Sources,
    under: Option<Arc<Tree>>,
    exports: Mutex<HashMap<String, Arc<Functions>>>,
    row_types: Mutex<HashMap<String, Defs>>,
    types: Mutex<HashMap<(String, String), Typed>>,
    names_of: Mutex<HashMap<String, Arc<ModuleTypes>>>,
    reading: Mutex<()>,
    new_types: Mutex<Vec<(Arc<TypeOverrides>, Arc<NewTypes>)>>,
}

impl Tree {
    fn new(sources: Sources, under: Option<Arc<Tree>>) -> Arc<Tree> {
        Arc::new_cyclic(|this| Tree {
            this: Weak::clone(this),
            sources,
            under,
            exports: Mutex::default(),
            row_types: Mutex::default(),
            types: Mutex::default(),
            names_of: Mutex::default(),
            reading: Mutex::default(),
            new_types: Mutex::default(),
        })
    }
}

thread_local! {
    static BUSY: RefCell<HashSet<(String, Option<String>)>> = RefCell::new(HashSet::new());
}

thread_local! {
    static HELD: Cell<usize> = const { Cell::new(0) };
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Reading<'t> {
    _guard: Option<MutexGuard<'t, ()>>,
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        HELD.set(HELD.get() - 1);
    }
}

struct Busy((String, Option<String>));

impl Busy {
    fn mark(module: &str, name: Option<&str>) -> Option<Busy> {
        let key = (module.to_string(), name.map(str::to_string));
        BUSY.with_borrow_mut(|all| all.insert(key.clone()))
            .then(|| Busy(key))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.with_borrow_mut(|all| all.remove(&self.0));
    }
}

/// The helpers and sources of the modules of a checked tree, by module name.
pub struct HelperIndex {
    pub modules: HashMap<String, Dict<Helper>>,
    under: Option<Arc<HelperIndex>>,
    tree: Arc<Tree>,
    version: Version,
    read: Arc<Mutex<Read>>,
    names: Arc<HashSet<String>>,
    pattern: Option<Regex>,
    words: Arc<Words>,
}

/// Whether a module of `text` may define helpers; no other is read for them.
pub fn defines_helpers(text: &str) -> bool {
    text.contains("Annotated") && text.contains("sqlty") && text.contains("SQL")
}

/// The helpers `source` defines, as [`Builder::add_found`] takes them; read only where
/// [`defines_helpers`].
pub fn helpers_of(source: &Source) -> Dict<Helper> {
    index_functions(source)
}

fn alternation(names: &HashSet<String>) -> Option<Regex> {
    let escaped: Vec<String> = sorted(names).into_iter().map(regex::escape).collect();
    (!escaped.is_empty())
        .then(|| Regex::new(&escaped.join("|")).ok())
        .flatten()
}

fn sorted(names: &HashSet<String>) -> Vec<&str> {
    let mut sorted: Vec<&str> = names.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted
}

/// An index being filled.
pub struct Builder {
    modules: HashMap<String, Dict<Helper>>,
    under: Option<Arc<HelperIndex>>,
    tree: Option<Arc<Tree>>,
    added: Sources,
    version: Version,
    read: Arc<Mutex<Read>>,
}

impl Builder {
    pub fn new(version: Version) -> Self {
        Builder {
            modules: HashMap::new(),
            under: None,
            tree: None,
            added: HashMap::new(),
            version,
            read: Arc::default(),
        }
    }

    fn sources(&self) -> &Sources {
        self.tree.as_ref().map_or(&self.added, |tree| &tree.sources)
    }

    fn source_of(&self, module: &str) -> Option<&Arc<Module>> {
        match &self.tree {
            Some(tree) => tree.source_of(module),
            None => {
                (self.added.get(module)).or_else(|| self.under.as_ref()?.tree.source_of(module))
            }
        }
    }

    fn helpers_mut(&mut self, module: String) -> &mut Dict<Helper> {
        let under = self.under.as_ref();
        self.modules.entry(module).or_insert_with_key(|module| {
            under
                .and_then(|under| under.helpers_in(module))
                .cloned()
                .unwrap_or_default()
        })
    }

    /// Index `source` as module `module` with its helpers `found` by `helpers_of`, so that
    /// sources can be read in parallel and one source shared by the names of its module.
    pub fn add_found(&mut self, module: &str, source: Arc<Module>, found: &Dict<Helper>) -> bool {
        if let Some(tree) = self.tree.take() {
            self.added.clone_from(&tree.sources);
        }
        if !found.is_empty() {
            let known = self.helpers_mut(module.to_string());
            for (name, helper) in found.iter() {
                known.insert(
                    name,
                    Helper {
                        returned: helper.returned.clone().defined_in(&source),
                        ..helper.clone()
                    },
                );
            }
        }
        self.added.insert(Arc::from(module), source);
        !found.is_empty()
    }

    /// `HelperIndex.register`: `import_path` (`pkg.mod.func` or `pkg.mod.Class.method`) as
    /// a helper taking its query as `query` and its row type as `row`, see
    /// `[[tool.sqlty.functions]]`. Its definition is read from an indexed module, or from
    /// the first of `roots` holding it.
    pub fn register(
        &mut self,
        import_path: &str,
        query: &str,
        row: Option<&str>,
        roots: Roots<'_>,
        database: Option<&str>,
    ) {
        let parts: Vec<&str> = import_path.split('.').collect();
        for i in (1..parts.len()).rev() {
            let name = parts[i..].join(".");
            let Some(mut found) = self.definition(&parts[..i], &name, query, row, roots, 0) else {
                continue;
            };
            found.configured = true;
            found.database = database.map(str::to_string);
            self.helpers_mut(parts[..i].join(".")).insert(&name, found);
            return;
        }
        let keywords: HashSet<String> = [Some(query), row]
            .into_iter()
            .flatten()
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect();
        for back in [1, 2] {
            if parts.len() > back {
                let i = parts.len() - back;
                let name = parts[i..].join(".");
                let found = Helper {
                    name: name.clone(),
                    positional: Vec::new(),
                    keywords: keywords.clone(),
                    query: query.to_string(),
                    row: row.map(str::to_string),
                    returned: Returned::default(),
                    kind: Kind::Function,
                    params: None,
                    rest: None,
                    named: None,
                    configured: true,
                    database: database.map(str::to_string),
                };
                self.helpers_mut(parts[..i].join(".")).insert(&name, found);
            }
        }
    }

    fn definition(
        &self,
        parts: &[&str],
        name: &str,
        query: &str,
        row: Option<&str>,
        roots: Roots<'_>,
        depth: usize,
    ) -> Option<Helper> {
        let module = parts.join(".");
        let source = match self.source_of(&module) {
            Some(known) => Arc::clone(known.source()?),
            None => self.module_source(parts, roots)?,
        };
        let wanted: Vec<&str> = [Some(query), row].into_iter().flatten().collect();
        let named: Vec<_> = definitions(&source)
            .into_iter()
            .filter(|(known, _, _)| known == name)
            .collect();
        let found = named.iter().min_by_key(|(_, function, _)| {
            let names = parameter_names(function);
            rank(function, wanted.iter().all(|name| names.contains(*name)))
        });
        if let Some((_, function, kind)) = found {
            let functions: Vec<_> = named.iter().map(|(_, function, _)| *function).collect();
            let found = helper(
                name.to_string(),
                function,
                *kind,
                query.to_string(),
                row.map(str::to_string),
            );
            return Some(Helper {
                returned: returned(&functions, row)
                    .defined_in(&Arc::new(Module::parsed(Arc::clone(&source)))),
                ..found
            });
        }
        if depth > 8 {
            return None;
        }
        let (head, rest) = match name.split_once('.') {
            Some((head, rest)) => (head, format!(".{rest}")),
            None => (name, String::new()),
        };
        let targets = source.targets_in(source.module.as_deref().or(Some(&module)));
        let (exports, _) = &*targets;
        let (target, original) = exports.get(head)?;
        let parts: Vec<&str> = target.split('.').collect();
        self.definition(
            &parts,
            &format!("{original}{rest}"),
            query,
            row,
            roots,
            depth + 1,
        )
    }

    fn module_source(&self, parts: &[&str], roots: Roots<'_>) -> Option<Arc<Source>> {
        let module = parts.join(".");
        for root in roots.paths {
            for key in crate::project::module_files(root, &module) {
                let known = lock(&self.read).get(&key).cloned();
                let source = match known {
                    Some(source) => source,
                    None => {
                        let source = match (roots.read)(&key.0) {
                            None => None,
                            Some(text) => {
                                let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
                                let source = Source::new(text, self.version)?;
                                Some(Arc::new(source.named(Some(&key.1))))
                            }
                        };
                        lock(&self.read).insert(key, source.clone());
                        source
                    }
                };
                if source.is_some() {
                    return source;
                }
            }
        }
        None
    }

    /// The index of these modules over those of `under`, finding helper names as
    /// `wider` does, which holds both.
    pub fn build_over(
        self,
        under: Option<Arc<HelperIndex>>,
        wider: &HelperIndex,
    ) -> Arc<HelperIndex> {
        Arc::new(HelperIndex {
            modules: self.modules,
            tree: Tree::new(
                self.added,
                under.as_ref().map(|under| Arc::clone(&under.tree)),
            ),
            under,
            version: self.version,
            read: self.read,
            names: wider.names.clone(),
            pattern: wider.pattern.clone(),
            words: wider.words.clone(),
        })
    }

    /// The index, to check modules against.
    pub fn build(self) -> Arc<HelperIndex> {
        let names: HashSet<String> = self
            .modules
            .values()
            .flat_map(Dict::iter)
            .map(|(name, _)| name.rsplit('.').next().unwrap_or(name).to_string())
            .collect();
        let mut names = names;
        let mut added = names.clone();
        let defined = (names.len(), alternation(&names));
        for round in 0..8 {
            if added.is_empty() {
                break;
            }
            let aliased = (round > 0).then(|| alternation(&added));
            let named = aliased.as_ref().unwrap_or(&defined.1);
            let mut renamed = HashSet::new();
            let aliases = |known: &&Arc<Module>| {
                known.imports_as()
                    && named
                        .as_ref()
                        .is_none_or(|named| named.is_match(&known.text))
            };
            let aliasing: Vec<&Arc<Source>> = match rayon::current_thread_index() {
                Some(_) => self
                    .sources()
                    .par_iter()
                    .map(|(_, known)| known)
                    .filter(aliases)
                    .filter_map(|known| known.source())
                    .collect(),
                None => {
                    let sources = self.sources().values().filter(aliases);
                    sources.filter_map(|known| known.source()).collect()
                }
            };
            for source in aliasing {
                renamed.extend(
                    source
                        .targets()
                        .0
                        .iter()
                        .filter(|(local, (_, original))| {
                            names.contains(original.as_str()) && !names.contains(local.as_str())
                        })
                        .map(|(local, _)| local.to_string()),
                );
            }
            names.extend(renamed.iter().cloned());
            added = renamed;
        }
        let (names, pattern, words) = match &self.under {
            Some(under) if names.is_subset(&under.names) => (
                Arc::clone(&under.names),
                under.pattern.clone(),
                under.words.clone(),
            ),
            _ => {
                if let Some(under) = &self.under {
                    names.extend(HashSet::clone(&under.names));
                }
                let pattern = match defined {
                    (count, pattern) if count == names.len() => pattern,
                    _ => alternation(&names),
                };
                let words = Arc::new(Words::new(sorted(&names)));
                (Arc::new(names), pattern, words)
            }
        };
        let under = self.under;
        let tree = (self.tree).unwrap_or_else(|| {
            Tree::new(
                self.added,
                under.as_ref().map(|under| Arc::clone(&under.tree)),
            )
        });
        Arc::new(HelperIndex {
            modules: self.modules,
            under,
            tree,
            version: self.version,
            read: self.read,
            names,
            pattern,
            words,
        })
    }
}

impl HelperIndex {
    /// `HelperIndex.fork`: a copy to `register` more helpers in; the sources are shared.
    pub fn fork(&self) -> Builder {
        Builder {
            modules: self.modules.clone(),
            under: self.under.clone(),
            tree: Some(Arc::clone(&self.tree)),
            added: HashMap::new(),
            version: self.version,
            read: Arc::clone(&self.read),
        }
    }

    /// A builder of modules seen before this index's, which stays shared.
    pub fn overlay(self: &Arc<Self>) -> Builder {
        let mut builder = Builder::new(self.version);
        builder.under = Some(Arc::clone(self));
        builder.read = Arc::clone(&self.read);
        builder
    }

    /// The module `module` as it was added.
    pub fn module(&self, module: &str) -> Option<&Arc<Module>> {
        self.tree.source_of(module)
    }

    /// The helpers module `module` defines.
    pub fn helpers_in(&self, module: &str) -> Option<&Dict<Helper>> {
        (self.modules.get(module)).or_else(|| self.under.as_ref()?.helpers_in(module))
    }

    /// Whether some module defines a helper.
    pub fn has_helpers(&self) -> bool {
        !self.modules.is_empty() || self.under.as_ref().is_some_and(|under| under.has_helpers())
    }

    /// The index with the modules `names` read from `source`, for a module whose edit
    /// defines no helper and aliases none, so only what was read of the modules changes.
    pub fn replaced(&self, names: &[String], source: &Arc<Module>) -> Arc<HelperIndex> {
        let mut sources = self.tree.sources.clone();
        for name in names {
            sources.insert(Arc::from(name.as_str()), Arc::clone(source));
        }
        Arc::new(HelperIndex {
            modules: self.modules.clone(),
            under: self.under.clone(),
            tree: Tree::new(sources, self.tree.under.clone()),
            version: self.version,
            read: self.read.clone(),
            names: self.names.clone(),
            pattern: self.pattern.clone(),
            words: self.words.clone(),
        })
    }

    /// The module `module` parsed and kept.
    pub fn source(&self, module: &str) -> Option<&Arc<Source>> {
        self.module(module)?.source()
    }

    /// The Python version the modules are read as.
    pub fn version(&self) -> Version {
        self.version
    }

    /// The unqualified names of the indexed helpers, methods included.
    pub fn names(&self) -> &HashSet<String> {
        &self.names
    }

    pub(crate) fn words(&self) -> Arc<Words> {
        Arc::clone(&self.words)
    }

    /// Whether `text` contains the name of some helper, so it may call one.
    pub fn mentions(&self, text: &str) -> bool {
        self.pattern
            .as_ref()
            .map_or(!self.names.is_empty(), |pattern| pattern.is_match(text))
    }

    /// The types and row types of the modules.
    pub fn types(&self) -> Arc<dyn Index> {
        Arc::<Tree>::clone(&self.tree)
    }

    /// The helper `name` (maybe `Class.method`) of `module`, following the names the module
    /// re-exports, so a helper imported through a package is still found.
    pub fn get(&self, module: &str, name: &str) -> Option<&Helper> {
        self.get_at(module, name, 0)
    }

    /// The value of `NAME` or `module.NAME` that `source` imports from a checked module, with
    /// the source it is an expression of, so a query built from it can be read. Only a
    /// module-level name assigned once counts; `module` names `source` when it has none.
    pub fn fragment<'a>(
        &'a self,
        source: &Source,
        dotted: &str,
        module: Option<&str>,
    ) -> Option<(&'a Source, &'a Expr)> {
        let (functions, modules) = &*source.targets_in(source.module.as_deref().or(module));
        self.constant(functions, modules, dotted)
    }

    /// The function `dotted` names in `source`, defined in a module of the index:
    /// a name it imports, or `module.function`.
    pub fn function<'a>(
        &'a self,
        source: &Source,
        dotted: &str,
        module: Option<&str>,
    ) -> Option<(&'a Source, &'a StmtFunctionDef)> {
        let (functions, modules) = &*source.targets_in(source.module.as_deref().or(module));
        let (module, name) = match dotted.rsplit_once('.') {
            None => functions
                .get(dotted)
                .map(|(m, o)| (m.to_string(), o.as_str()))?,
            Some((prefix, name)) => (module_of(prefix, modules), name),
        };
        self.tree.value(&module, name, Source::function, 0)
    }

    fn constant(
        &self,
        functions: &Functions,
        modules: &Table,
        dotted: &str,
    ) -> Option<(&Source, &Expr)> {
        match dotted.rsplit_once('.') {
            None => {
                let (module, original) = functions.get(dotted)?;
                self.tree.constant(module, original, 0)
            }
            Some((prefix, name)) => self.tree.constant(&module_of(prefix, modules), name, 0),
        }
    }

    /// The row types of `source`, read once per module; `None` unless `source` is the parsed
    /// module the index holds.
    pub fn definitions(&self, source: &Source) -> Option<Defs> {
        let module = source.module.as_deref()?;
        let known = self.tree.source_of(module)?.source()?;
        std::ptr::eq(&**known, source).then(|| self.tree.definitions(module, known))
    }

    fn get_at(&self, module: &str, name: &str, depth: usize) -> Option<&Helper> {
        if let Some(found) = self
            .helpers_in(module)
            .and_then(|helpers| helpers.get(name))
        {
            return Some(found);
        }
        if depth > 8 {
            return None;
        }
        let source = self.tree.source_of(module)?.source()?;
        let exports = self.tree.reexports(module, source);
        let (head, rest) = match name.split_once('.') {
            Some((head, rest)) => (head, format!(".{rest}")),
            None => (name, String::new()),
        };
        let (target, original) = exports.get(head)?;
        self.get_at(target, &format!("{original}{rest}"), depth + 1)
    }
}

impl Tree {
    fn parsed(&self, module: &str, depth: usize) -> Option<&Arc<Source>> {
        (depth <= 8).then(|| self.source_of(module)?.source())?
    }

    fn source_of(&self, module: &str) -> Option<&Arc<Module>> {
        (self.sources.get(module)).or_else(|| self.under.as_ref()?.source_of(module))
    }

    fn reexports(&self, module: &str, source: &Source) -> Arc<Functions> {
        if let Some(found) = lock(&self.exports).get(module) {
            return Arc::clone(found);
        }
        let name = source.module.as_deref().unwrap_or(module);
        let exports = Arc::new(imports_of(&source.entries, Some(name)).0);
        lock(&self.exports).insert(module.to_string(), Arc::clone(&exports));
        exports
    }

    fn typed(&self, module: &str, name: &str, hops: usize) -> Option<Typed> {
        let Some(source) = self.source_of(module).and_then(|known| known.source()) else {
            return Some((None, 0));
        };
        let key = (module.to_string(), name.to_string());
        let known = || lock(&self.types).get(&key).cloned();
        let mut reading = None;
        if let Some(found) = known().or_else(|| {
            reading = Some(self.read());
            known()
        }) {
            return (found.1 <= hops).then_some(found);
        }
        let Some(busy) = Busy::mark(module, Some(name)) else {
            return Some((None, 0));
        };
        let names = {
            let known = lock(&self.names_of).get(module).cloned();
            known.unwrap_or_else(|| {
                let index: Option<Arc<dyn Index>> = self.this.upgrade().map(|this| this as _);
                let names = Arc::new(ModuleTypes::new(
                    Arc::clone(source),
                    index.as_ref(),
                    Some(module),
                ));
                lock(&self.names_of).insert(module.to_string(), Arc::clone(&names));
                names
            })
        };
        let found = if names.is_local(name) {
            let ty = crate::parse::expression(name).and_then(|parsed| {
                source
                    .resolver(Known::Imported)
                    .resolve(&parsed.syntax().body, name, &*names)
            });
            (ty, 0)
        } else {
            match self.reexports(module, source).get(name) {
                Some((target, original)) => {
                    let (ty, behind) = self.typed(target, original, hops.checked_sub(1)?)?;
                    (ty, behind + 1)
                }
                None => (None, 0),
            }
        };
        drop(busy);
        lock(&self.types).insert(key, found.clone());
        Some(found)
    }

    fn constant(&self, module: &str, name: &str, depth: usize) -> Option<(&Source, &Expr)> {
        self.value(module, name, Source::constant, depth)
    }

    fn value<'s, T>(
        &'s self,
        module: &str,
        name: &str,
        read: for<'a> fn(&'a Source, &str) -> Option<&'a T>,
        depth: usize,
    ) -> Option<(&'s Source, &'s T)> {
        let source = self.parsed(module, depth)?;
        if let Some(value) = read(source, name) {
            return Some((source, value));
        }
        let exports = self.reexports(module, source);
        let (target, original) = exports.get(name)?;
        self.value(target, original, read, depth + 1)
    }

    fn definitions(&self, module: &str, source: &Arc<Source>) -> Defs {
        let known = || lock(&self.row_types).get(module).cloned();
        let mut reading = None;
        if let Some(defs) = known().or_else(|| {
            reading = Some(self.read());
            known()
        }) {
            return defs;
        }
        let Some(busy) = Busy::mark(module, None) else {
            return Arc::default();
        };
        let index: Option<Arc<dyn Index>> = self.this.upgrade().map(|this| this as _);
        let defs = Arc::new(extract_type_definitions(
            source,
            index.as_ref(),
            Some(module),
        ));
        drop(busy);
        lock(&self.row_types).insert(module.to_string(), Arc::clone(&defs));
        defs
    }

    fn read(&self) -> Reading<'_> {
        let guard = (HELD.get() == 0).then(|| lock(&self.reading));
        HELD.set(HELD.get() + 1);
        Reading { _guard: guard }
    }

    fn row_type_at(&self, module: &str, name: &str, depth: usize) -> Option<RowType> {
        let source = self.parsed(module, depth)?;
        let defs = self.definitions(module, source);
        if let Some(info) = defs.get(name) {
            return Some(RowType {
                info: Arc::clone(info),
                defs,
            });
        }
        let exports = self.reexports(module, source);
        let (target, original) = exports.get(name)?;
        self.row_type_at(target, original, depth + 1)
    }
}

impl Index for Tree {
    fn type_of(&self, source: &Source, dotted: &str) -> Option<Ty> {
        let (module, name) = target(source, dotted)?;
        self.typed(&module, &name, 8)?.0
    }

    fn new_types(&self, overrides: &Arc<TypeOverrides>) -> Arc<NewTypes> {
        let known = lock(&self.new_types);
        if let Some((_, found)) = known.iter().find(|(key, _)| Arc::ptr_eq(key, overrides)) {
            return Arc::clone(found);
        }
        drop(known);
        let mut found = NewTypes::default();
        for path in overrides.column_types().collect::<BTreeSet<&str>>() {
            let typed =
                (path.rsplit_once('.')).and_then(|(module, name)| self.typed(module, name, 8)?.0);
            if let Some(Ty::NewType(ty)) = typed {
                found.insert(path, ty);
            }
        }
        let found = Arc::new(found);
        lock(&self.new_types).push((Arc::clone(overrides), Arc::clone(&found)));
        found
    }

    fn row_type(&self, source: &Source, dotted: &str) -> Option<RowType> {
        let (module, name) = target(source, dotted)?;
        self.row_type_at(&module, &name, 0)
    }

    fn type_alias(&self, source: &Source, dotted: &str) -> Option<(&Source, &Expr)> {
        let (module, name) = target(source, dotted)?;
        self.value(&module, &name, Source::type_alias, 0)
    }

    fn alias(&self, source: &Source, dotted: &str) -> Option<(&Source, &Stmt)> {
        let (module, name) = target(source, dotted)?;
        self.value(&module, &name, Source::alias, 0)
    }
}
