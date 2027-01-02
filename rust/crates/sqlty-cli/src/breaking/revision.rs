use std::borrow::BorrowMut;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sqlty_project::{FileSettings, Flags, Options, Shared, Workspace};
use sqlty_python::index::{defines_helpers, helpers_of, Builder, HelperIndex, Module, Roots};
use sqlty_python::project::Discovery;
use sqlty_python::types::stdlib::Version;
use sqlty_sql::analyzer::Schema;

/// A Python file of a revision, or a `.sql` file of named queries (no `module`).
pub struct File {
    /// Relative to the revision's root.
    pub relative: PathBuf,
    /// The text, line endings read as `\n`.
    pub text: Arc<str>,
    /// The module name, `.__init__` for a package.
    pub module: Option<String>,
    /// The module names its helpers are imported by.
    pub names: Vec<String>,
    /// The dotted path the scripts of each folder above it import it by.
    pub nested: BTreeMap<PathBuf, String>,
    /// What it is checked with.
    pub settings: Arc<FileSettings>,
}

/// The `types` of a configuration, sorted, so that equal overrides compare equal.
pub type Types = Vec<(String, String)>;

pub(super) type Key = (Option<Arc<str>>, &'static str, Types);

pub(super) fn key_of(settings: &FileSettings) -> Key {
    let (_, dialect, types) = settings.schema_key();
    (settings.schema_sql.clone(), dialect, types.to_vec())
}

/// The schema another revision gives a file.
pub struct Against {
    pub(super) key: Key,
    pub(super) schema: Option<Schema>,
    pub(super) migrations: Option<Arc<str>>,
}

impl Against {
    fn of(settings: &FileSettings) -> Self {
        Self {
            key: key_of(settings),
            schema: settings.schema.clone(),
            migrations: settings.migrations_sql.clone(),
        }
    }

    pub(super) fn none(own: &FileSettings) -> Self {
        Self {
            key: (None, own.dialect, own.types.clone()),
            schema: None,
            migrations: None,
        }
    }

    pub(super) fn settings(self, own: &FileSettings) -> Option<FileSettings> {
        if self.key == key_of(own) {
            return None;
        }
        let (schema_sql, _, types) = self.key;
        Some(FileSettings {
            schema: self.schema,
            schema_sql,
            types,
            ..own.clone()
        })
    }
}

/// A revision whose files are checked: a git revision or a snapshot.
pub trait Queries {
    /// The files, with their settings.
    fn files(&mut self) -> Result<Vec<File>, String>;
    /// The helpers `file` calls.
    fn helpers(&mut self, file: &File) -> Arc<HelperIndex>;
}

/// A revision whose schema the other revision's queries are checked against.
pub trait Schemas {
    /// The schema of the file `relative`, checked with `own`.
    fn against(&mut self, relative: &Path, own: &FileSettings) -> Result<Against, String>;
    /// The schema of the database `name` of the configuration of `directory`, for a
    /// database no file of the head is checked against.
    fn database(
        &mut self,
        directory: &Path,
        name: &str,
        own: &FileSettings,
    ) -> Result<Against, String>;
}

/// A checkout of the project at one revision, read as `sqlty check` reads it.
pub struct Revision<W> {
    /// How findings name it.
    pub label: String,
    /// Its root.
    pub root: PathBuf,
    /// Its project.
    pub workspace: W,
}

impl Revision<Workspace> {
    /// `paths` (relative to `root`) of the checkout at `root`, read with no flags.
    pub fn open(
        label: &str,
        root: &Path,
        paths: &[PathBuf],
        files: Shared,
        version: Version,
        extra_roots: Vec<PathBuf>,
    ) -> Result<Self, String> {
        let options = Options {
            flags: Flags {
                cwd: root.to_path_buf(),
                ..Flags::default()
            },
            discovery: Discovery::new(Box::new(files.clone()), root),
            version,
            extra_roots,
            force_exclude: false,
            parse: true,
        };
        Ok(Self {
            label: label.to_string(),
            root: root.to_path_buf(),
            workspace: Workspace::open(paths, files, options)?,
        })
    }
}

pub(super) fn relative(root: &Path, path: &Path) -> PathBuf {
    root.join(path)
        .strip_prefix(root)
        .map_or_else(|_| path.to_path_buf(), Path::to_path_buf)
}

impl<W: BorrowMut<Workspace>> Queries for Revision<W> {
    fn files(&mut self) -> Result<Vec<File>, String> {
        let mut found = Vec::new();
        let workspace: &mut Workspace = self.workspace.borrow_mut();
        let mut nested = workspace.nested_names();
        for path in workspace.files().to_vec() {
            let nested = nested.remove(&path).unwrap_or_default();
            let names = workspace.names(&path).unwrap_or_default();
            let init = path.file_name().is_some_and(|name| name == "__init__.py");
            let module = format!("{}{}", names[0], if init { ".__init__" } else { "" });
            let names = workspace
                .shared_names_of(&path)
                .unwrap_or_default()
                .to_vec();
            found.push(File {
                relative: relative(&self.root, &path),
                text: workspace.shared_text(&path).cloned().unwrap_or_default(),
                module: Some(module),
                names,
                nested: (nested.into_iter())
                    .map(|(folder, name)| (relative(&self.root, &folder), name))
                    .collect(),
                settings: workspace.settings(&path)?,
            });
        }
        let disk = Shared(Arc::new(sqlty_project::Disk));
        for path in workspace.query_files()? {
            let text = disk.text(&self.root.join(&path)).unwrap_or_default();
            found.push(File {
                relative: relative(&self.root, &path),
                text: Arc::from(text.replace("\r\n", "\n")),
                module: None,
                names: Vec::new(),
                nested: BTreeMap::new(),
                settings: workspace.settings(&path)?,
            });
        }
        Ok(found)
    }

    fn helpers(&mut self, file: &File) -> Arc<HelperIndex> {
        let path = self.root.join(&file.relative);
        (self.workspace.borrow_mut()).module_helpers(&path, &file.settings)
    }
}

impl<W: BorrowMut<Workspace>> Schemas for Revision<W> {
    fn against(&mut self, relative: &Path, _own: &FileSettings) -> Result<Against, String> {
        let path = self.root.join(relative);
        let settings = self.workspace.borrow_mut().settings(&path)?;
        Ok(Against::of(&settings))
    }

    fn database(
        &mut self,
        directory: &Path,
        name: &str,
        own: &FileSettings,
    ) -> Result<Against, String> {
        let path = self.root.join(directory).join("_");
        let found = self.workspace.borrow_mut().database(&path, name)?;
        Ok(found.map_or_else(|| Against::none(own), |settings| Against::of(&settings)))
    }
}

pub(super) fn index_of(files: &[File], version: Version) -> Arc<HelperIndex> {
    let mut builder = Builder::new(version);
    for file in files {
        if let Some(source) = module(file, version) {
            add(&mut builder, &source, &file.names);
        }
    }
    builder.build()
}

pub(super) fn folder(file: &File) -> Option<&Path> {
    let module = file.module.as_deref()?;
    let module = module.strip_suffix(".__init__").unwrap_or(module);
    let shared = file.names.iter().any(|name| name == module);
    (!shared).then(|| file.relative.parent().unwrap_or(Path::new("")))
}

pub(super) fn folder_index(
    index: &Arc<HelperIndex>,
    files: &[File],
    folder: &Path,
    version: Version,
) -> Arc<HelperIndex> {
    let mut builder = index.overlay();
    for file in files {
        let own = self::folder(file) == Some(folder);
        let named = file.nested.get(folder);
        let named = named.or(file.module.as_ref().filter(|_| own));
        if let Some((name, source)) = named.zip(module(file, version)) {
            add(
                &mut builder,
                &source.renamed(name),
                std::slice::from_ref(name),
            );
        }
    }
    builder.build()
}

fn module(file: &File, version: Version) -> Option<Arc<Module>> {
    let name = file.module.as_deref()?;
    Some(Arc::new(Module::new(Arc::clone(&file.text), name, version)))
}

fn add(builder: &mut Builder, source: &Arc<Module>, names: &[String]) {
    let helpers = match defines_helpers(&source.text) {
        true => source.source().map(|parsed| helpers_of(parsed)),
        false => None,
    };
    let helpers = helpers.unwrap_or_default();
    for name in names {
        builder.add_found(name, Arc::clone(source), &helpers);
    }
}

pub(super) fn configured(index: &HelperIndex, settings: &FileSettings) -> Arc<HelperIndex> {
    let mut forked = index.fork();
    let read = |_: &Path| None;
    for function in &settings.functions {
        let roots = Roots {
            paths: &[],
            read: &read,
        };
        forked.register(
            &function.import_path,
            &function.query,
            function.row.as_deref(),
            roots,
            function.database.as_deref(),
        );
    }
    forked.build()
}

pub(super) fn parents(path: &Path) -> impl Iterator<Item = &Path> {
    path.ancestors().skip(1).map(dot)
}

pub(super) fn dot(path: &Path) -> &Path {
    match path.as_os_str().is_empty() {
        true => Path::new("."),
        false => path,
    }
}
