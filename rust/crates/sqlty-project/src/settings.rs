use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use rayon::prelude::*;

use sqlty_python::config;
use sqlty_python::json_types::JsonTypes;
use sqlty_python::project::{self, Discovery, Files, Matched, Route, Router};
use sqlty_python::queries;
use sqlty_python::rewriter::ImportStyle;
use sqlty_python::row_types::RowStyle;
use sqlty_python::types::stdlib::Version;
use sqlty_sql::analyzer::{self, Databases, Schema, SchemaData, TypeOverrides};
use sqlty_sql::migrations::{up_sections, MigrationTool};
use sqlty_sql::Pattern;
use toml::{Table, Value};

use crate::files::Shared;
use crate::flags::{Flags, Loaded};

/// `max-query-variants` when `preview` is on and it is not set.
pub const MAX_QUERY_VARIANTS: usize = 64;

type LoadKey = (String, &'static str, Vec<(String, String)>);
type Load<'a> = (&'a str, &'static str, &'a [(String, String)]);
type Group<'a> = (&'static str, &'a [(String, String)], Vec<&'a str>);

type Named = (String, FileSettings, Sources, Vec<(String, String)>);

#[derive(Clone)]
struct Sources {
    schema: Option<SchemaText>,
    migrations: Option<SchemaText>,
}

impl Sources {
    fn of(schema: Option<SchemaText>, migrations: Option<SchemaText>) -> Self {
        match schema {
            Some(schema) => Self {
                schema: Some(schema),
                migrations,
            },
            None => Self {
                schema: migrations.clone().filter(|text| !text.files.is_empty()),
                migrations,
            },
        }
    }
}

#[derive(Clone, Default)]
struct SchemaText {
    text: String,
    files: Vec<PathBuf>,
    starts: Vec<usize>,
}

/// A `[[tool.sqlty.functions]]` entry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Function {
    /// `pkg.mod.func` or `pkg.mod.Class.method`.
    pub import_path: String,
    /// The parameter taking the query.
    pub query: String,
    /// The parameter taking the row type.
    pub row: Option<String>,
    /// The database a `[tool.sqlty.databases.NAME]` entry reads its queries against.
    pub database: Option<String>,
}

/// What a file is checked with.
#[derive(Clone)]
pub struct FileSettings {
    /// The SQL dialect.
    pub dialect: &'static str,
    /// The schema, with the other databases of the project.
    pub schema: Option<Schema>,
    /// The SQL `schema` was loaded from.
    pub schema_sql: Option<Arc<str>>,
    /// The files `schema_sql` was read from, in order.
    pub schema_files: Arc<[PathBuf]>,
    /// Where each of `schema_files` starts in `schema_sql`.
    pub schema_starts: Vec<usize>,
    /// The SQL of `migrations`, what migration rules judge: `schema_sql` without it.
    pub migrations_sql: Option<Arc<str>>,
    /// The files `migrations_sql` was read from, in order.
    pub migration_files: Arc<[PathBuf]>,
    /// `migration-tool`.
    pub migration_tool: Option<MigrationTool>,
    /// The column type overrides the schema is loaded with: `types` over those of
    /// `driver`, then those of `deprecated-columns` and `tenancy`, sorted.
    pub types: Vec<(String, String)>,
    /// `import-style`.
    pub import_style: Option<String>,
    /// `untyped = "sentinel"`.
    pub untyped: bool,
    /// `json-types`.
    pub json_types: JsonTypes,
    /// `param-types`, on unless set to `false`.
    pub param_types: bool,
    /// `row-style`.
    pub row_style: RowStyle,
    /// Whether the Python version, when set by `--python-version`, `python-version` or
    /// `requires-python`, is 3.15 or later, so generated `TypedDict`s are closed.
    pub closed_params: bool,
    /// The severity of each rule the configuration sets.
    pub rules: HashMap<String, String>,
    /// `max-query-variants`, or [`MAX_QUERY_VARIANTS`]; `None` when `preview` is off.
    pub variants: Option<usize>,
    /// `coerce-row-types`.
    pub coerce: HashSet<String>,
    /// `functions`, with those of every database.
    pub functions: Vec<Function>,
    /// `format-command`.
    pub format_command: Vec<String>,
    /// `queries`, relative to `base`.
    pub queries: Vec<String>,
    /// `query-format`.
    pub query_format: queries::Format,
    /// The directory of the configuration, which its paths are relative to.
    pub base: Option<PathBuf>,
    /// The Python the sources are read as: `--python-version`, else `python-version`, else
    /// the lower bound of `requires-python`, else the environment's.
    pub version: Version,
    /// Where [`FileSettings::version`] comes from: `--python-version`, `--config`,
    /// `python-version`, `requires-python` or `environment`.
    pub version_from: &'static str,
}

/// The schemas of a run, each loaded once, and what could not be read of them.
#[derive(Default)]
pub struct Schemas {
    loaded: Mutex<HashMap<LoadKey, Schema>>,
    before: Mutex<HashMap<LoadKey, Schema>>,
    warnings: Mutex<(Vec<String>, usize, HashSet<String>)>,
}

impl Schemas {
    /// What the schemas could not read, each once, since the last call.
    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = self.warnings.lock().unwrap_or_else(PoisonError::into_inner);
        let (all, read, _) = &mut *warnings;
        let new = all[*read..].to_vec();
        *read = all.len();
        new
    }

    pub(crate) fn warn(&self, warning: String) {
        let mut warnings = self.warnings.lock().unwrap_or_else(PoisonError::into_inner);
        if warnings.2.insert(warning.clone()) {
            warnings.0.push(warning);
        }
    }

    fn load(
        &self,
        text: &str,
        dialect: &'static str,
        types: &[(String, String)],
    ) -> Result<Schema, String> {
        let key = (text.to_string(), dialect, types.to_vec());
        if let Some(found) = self.cached(&key) {
            return Ok(found);
        }
        let loaded = loaded_schema(text, dialect, types)?;
        Ok(self.store(key, loaded))
    }

    fn prefetch(&self, wanted: &[Load<'_>]) {
        let mut seen = HashSet::new();
        let mut groups: Vec<Group<'_>> = Vec::new();
        for &(text, dialect, types) in wanted {
            let key = (text.to_string(), dialect, types.to_vec());
            if !seen.insert((text, dialect, types)) || self.cached(&key).is_some() {
                continue;
            }
            match groups
                .iter_mut()
                .find(|(d, t, _)| *d == dialect && *t == types)
            {
                Some((_, _, texts)) => texts.push(text),
                None => groups.push((dialect, types, vec![text])),
            }
        }
        let loaded: Vec<_> = crate::pool::pool().install(|| {
            groups
                .par_iter()
                .map(|(dialect, types, texts)| {
                    let overrides = TypeOverrides::new(types, dialect).ok()?;
                    Some(analyzer::load_schemas_on_pool(texts, dialect, overrides))
                })
                .collect()
        });
        for ((dialect, types, texts), loaded) in groups.into_iter().zip(loaded) {
            for (text, loaded) in texts.into_iter().zip(loaded.into_iter().flatten()) {
                self.store((text.to_string(), dialect, types.to_vec()), loaded);
            }
        }
    }

    fn store(
        &self,
        key: LoadKey,
        (schema, skipped): (Schema, Vec<analyzer::SkippedObject>),
    ) -> Schema {
        let dialect = key.1;
        if !dialect
            .parse::<sqlty_sql::Dialect>()
            .is_ok_and(sqlty_sql::Dialect::checks_names)
        {
            self.warn(format!(
                "Table and column names are not checked for {dialect}"
            ));
        }
        for (kind, name) in skipped {
            self.warn(match kind {
                "statement" => {
                    format!("Schema statement could not be parsed and is ignored: {name}")
                }
                "limit" => format!("Schema is too large to load; ignored: {name}"),
                kind => {
                    format!("Schema {kind} {name} could not be parsed; its columns are unknown")
                }
            });
        }
        self.lock().insert(key, Arc::clone(&schema));
        schema
    }

    pub(crate) fn age(&self) {
        let loaded = std::mem::take(&mut *self.lock());
        *self.before.lock().unwrap_or_else(PoisonError::into_inner) = loaded;
    }

    fn cached(&self, key: &LoadKey) -> Option<Schema> {
        if let Some(found) = self.lock().get(key) {
            return Some(Arc::clone(found));
        }
        let mut before = self.before.lock().unwrap_or_else(PoisonError::into_inner);
        let found = before.remove(key)?;
        self.lock().insert(key.clone(), Arc::clone(&found));
        Some(found)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<LoadKey, Schema>> {
        self.loaded.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn loaded_schema(
    text: &str,
    dialect: &'static str,
    types: &[(String, String)],
) -> Result<(Schema, Vec<analyzer::SkippedObject>), String> {
    let overrides = TypeOverrides::new(types, dialect)
        .map_err(|error| format!("[tool.sqlty.types]: {error}"))?;
    Ok(analyzer::load_schema_on_pool(text, dialect, overrides))
}

/// The settings of the files of one directory: its project's, and those of each database.
pub struct Directory {
    own: Arc<FileSettings>,
    databases: Vec<(String, Arc<FileSettings>)>,
    routing: Option<Router>,
    routed: Mutex<HashMap<Matched, Arc<FileSettings>>>,
    cli_rules: Vec<(String, String)>,
}

impl Directory {
    pub(crate) fn new(
        config: Loaded,
        flags: &Flags,
        files: &Shared,
        schemas: &Schemas,
        version: Version,
    ) -> Result<Self, String> {
        let Loaded { table, base, label } = config;
        let text = |table: &Table, key: &str| {
            schema_text(&strings(table, key), base.as_deref()?, files, schemas)
        };
        let migrations = |table: &Table| match table.contains_key("migrations") {
            true => Some(text(table, "migrations").unwrap_or_default()),
            false => None,
        };
        let read = |table: &Table| Sources::of(text(table, "schema"), migrations(table));
        let flagged =
            |entries: &Value| schema_text(&entries_of(entries), &flags.cwd, files, schemas);
        let own_migrations = match &flags.migrations {
            Some(entries) => Some(flagged(entries).unwrap_or_default()),
            None => migrations(&table),
        };
        let schema_sql = match &flags.schema {
            Some(entries) => Sources::of(flagged(entries), own_migrations.clone()),
            None => Sources::of(text(&table, "schema"), own_migrations.clone()),
        };
        let requires = requires_python(base.as_deref().unwrap_or(&flags.cwd), files);
        let python = (requires, version);
        let own_dialect = flags.dialect.as_deref();
        let mut own = settings(&table, &label, flags, own_dialect, python, &base)?;
        let databases = table
            .get("databases")
            .and_then(Value::as_table)
            .cloned()
            .unwrap_or_default();
        if databases.is_empty() && !table.contains_key("version") {
            own.types = sorted(own_types(&table, own.dialect));
            own.schema = (schema_sql.schema.as_ref())
                .map(|schema| schemas.load(&schema.text, own.dialect, &own.types))
                .transpose()?;
            own.set_sources(schema_sql);
            return Ok(Self {
                routing: (base.as_deref())
                    .filter(|_| table.contains_key("overrides"))
                    .map(|base| Router::new(&table, &files.canonical(base))),
                routed: Mutex::default(),
                own: Arc::new(own),
                databases: Vec::new(),
                cli_rules: flags.rules(),
            });
        }
        let own_dialect_name = own.dialect;
        let mut named: Vec<Named> = Vec::new();
        named.push((
            analyzer::DEFAULT.to_string(),
            own,
            schema_sql.clone(),
            own_types(&table, own_dialect_name),
        ));
        let mut functions = Vec::new();
        for (name, database) in &databases {
            let database = database.as_table().cloned().unwrap_or_default();
            let merged = merged(&table, &database);
            let owns = database.contains_key("schema") || database.contains_key("migrations");
            let schema = match (owns, flags.migrations.is_some()) {
                (true, true) => Sources::of(text(&database, "schema"), own_migrations.clone()),
                (true, false) => read(&database),
                (false, flagged) => Sources {
                    schema: schema_sql.schema.clone(),
                    migrations: own_migrations.clone().filter(|_| flagged),
                },
            };
            let label = format!("{label} [tool.sqlty.databases.{name}]");
            let dialect = flags
                .dialect
                .as_deref()
                .filter(|_| !database.contains_key("dialect"));
            let settings = settings(&merged, &label, flags, dialect, python, &base)?;
            functions.extend(entries(&database, Some(name)));
            let types = own_types(&merged, settings.dialect);
            named.push((name.clone(), settings, schema, types));
        }
        let wanted: Vec<_> = named
            .iter()
            .filter_map(|(_, settings, schema, types)| {
                Some((
                    schema.schema.as_ref()?.text.as_str(),
                    settings.dialect,
                    types.as_slice(),
                ))
            })
            .collect();
        schemas.prefetch(&wanted);
        let plain: Vec<(String, &'static str, Option<Schema>)> = named
            .iter()
            .map(|(name, settings, schema, types)| {
                let schema = (schema.schema.as_ref())
                    .map(|schema| schemas.load(&schema.text, settings.dialect, types))
                    .transpose()?;
                Ok((name.clone(), settings.dialect, schema))
            })
            .collect::<Result<_, String>>()?;
        let versions: Vec<_> = std::iter::once((analyzer::DEFAULT, &table))
            .chain(
                databases
                    .iter()
                    .filter_map(|(name, database)| Some((name.as_str(), database.as_table()?))),
            )
            .filter_map(|(name, database)| {
                let inherits = database
                    .get("dialect")
                    .is_none_or(|own| Some(own) == table.get("dialect"));
                let spec = database
                    .get("version")
                    .or(table.get("version").filter(|_| inherits))?;
                Some((name.to_string(), spec.as_str()?.parse().ok()?))
            })
            .collect();
        let mut routed = Vec::new();
        for ((name, mut settings, schema, types), (.., cached)) in named.into_iter().zip(&plain) {
            let loaded = match cached {
                Some(cached) => Arc::clone(cached),
                None => loaded_schema("", settings.dialect, &types)?.0,
            };
            let others = plain
                .iter()
                .filter(|(other, ..)| *other != name)
                .cloned()
                .collect();
            let databases = Databases {
                name: name.clone(),
                absent: schema.schema.is_none(),
                others,
                versions: versions.clone(),
            };
            settings.schema = Some(SchemaData::with_databases(&loaded, databases));
            settings.set_sources(schema);
            settings.types = sorted(types);
            settings.functions.extend(functions.iter().cloned());
            routed.push((name, Arc::new(settings)));
        }
        let own = routed.remove(0).1;
        Ok(Self {
            own,
            databases: routed,
            routing: (base.as_deref()).map(|base| Router::new(&table, &files.canonical(base))),
            routed: Mutex::default(),
            cli_rules: flags.rules(),
        })
    }

    pub fn named(&self) -> impl Iterator<Item = (&str, &Arc<FileSettings>)> {
        std::iter::once((analyzer::DEFAULT, &self.own)).chain(
            self.databases
                .iter()
                .map(|(name, settings)| (name.as_str(), settings)),
        )
    }

    /// The directory of the configuration the directory's sources use.
    pub fn base(&self) -> Option<&Path> {
        self.own.base.as_deref()
    }

    /// The Python version the directory's sources are read as.
    pub fn version(&self) -> Version {
        self.own.version
    }

    /// The settings of the file at the resolved `path`: one per database and set of
    /// overrides its files match.
    pub fn file(&self, path: &Path) -> Arc<FileSettings> {
        let Some(router) = &self.routing else {
            return Arc::clone(&self.own);
        };
        let matched = router.matched(path, path);
        let mut routed = self.routed.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = routed.get(&matched) {
            return Arc::clone(found);
        }
        let route = router.route(&matched);
        let settings = route
            .database
            .as_ref()
            .and_then(|name| self.databases.iter().find(|(database, _)| database == name))
            .map_or(&self.own, |(_, settings)| settings);
        let settings = self.overridden(router, settings, &route);
        routed.insert(matched, Arc::clone(&settings));
        settings
    }

    pub(crate) fn schema_file(
        &self,
        settings: &Arc<FileSettings>,
        path: &Path,
        discovery: &Discovery,
    ) -> Arc<FileSettings> {
        match &self.routing {
            Some(router) => {
                let matched = router.matched(path, &discovery.resolved(path));
                self.overridden(router, settings, &router.route(&matched))
            }
            None => Arc::clone(settings),
        }
    }

    fn overridden(
        &self,
        router: &Router,
        settings: &Arc<FileSettings>,
        route: &Route,
    ) -> Arc<FileSettings> {
        if !router.overrides() || (route.rules.is_empty() && self.cli_rules.is_empty()) {
            return Arc::clone(settings);
        }
        let mut rules = settings.rules.clone();
        rules.extend(config::rule_entries(Some(&Value::Table(
            route.rules.clone(),
        ))));
        rules.extend(self.cli_rules.iter().cloned());
        Arc::new(FileSettings {
            rules,
            ..(**settings).clone()
        })
    }
}

/// What a schema is loaded from: two settings with one key check queries alike.
pub type SchemaKey<'a> = (Option<&'a str>, &'static str, &'a [(String, String)]);

impl FileSettings {
    fn set_sources(&mut self, sources: Sources) {
        if let Some(SchemaText {
            text,
            files,
            starts,
        }) = sources.schema
        {
            self.schema_sql = Some(Arc::from(text));
            self.schema_files = Arc::from(files);
            self.schema_starts = starts;
        }
        if let Some(SchemaText { text, files, .. }) = sources.migrations {
            self.migrations_sql = Some(Arc::from(text));
            self.migration_files = Arc::from(files);
        }
        if self.migrations_sql == self.schema_sql {
            self.migrations_sql.clone_from(&self.schema_sql);
        }
    }

    /// What [`FileSettings::schema`] is loaded from.
    pub fn schema_key(&self) -> SchemaKey<'_> {
        (self.schema_sql.as_deref(), self.dialect, &self.types)
    }
}

fn sorted(mut types: Vec<(String, String)>) -> Vec<(String, String)> {
    types.sort();
    types
}

/// The schema `text` defines in `dialect`, with the column types `types` overrides; fails
/// on an invalid entry of `types`.
pub fn load_schema(
    text: &str,
    dialect: &'static str,
    types: &[(String, String)],
) -> Result<Schema, String> {
    loaded_schema(text, dialect, types).map(|(schema, _)| schema)
}

fn merged(table: &Table, database: &Table) -> Table {
    let mut merged = table.clone();
    merged.remove("databases");
    for (key, value) in database {
        match (merged.get_mut(key), value) {
            (Some(Value::Table(own)), Value::Table(value))
                if matches!(key.as_str(), "rules" | "types" | "deprecated-columns") =>
            {
                match key == "rules" {
                    true => config::merge_rules(own, value.clone()),
                    false => own.extend(value.clone()),
                }
            }
            _ => {
                merged.insert(key.clone(), value.clone());
            }
        }
    }
    merged
}

fn settings_dialect(table: &Table) -> &'static str {
    dialect(table).unwrap_or("postgres")
}

fn dialect(table: &Table) -> Option<&'static str> {
    let name = table.get("dialect")?.as_str()?;
    name.parse::<sqlty_sql::Dialect>()
        .ok()
        .map(sqlty_sql::Dialect::name)
}

fn own_types(table: &Table, dialect: &str) -> Vec<(String, String)> {
    let mut types = match table.get("driver").and_then(Value::as_str) {
        Some(driver) => config::driver_types(driver, dialect),
        None => Vec::new(),
    };
    let own = table
        .get("types")
        .and_then(Value::as_table)
        .into_iter()
        .flatten();
    for (key, value) in own.filter_map(|(key, value)| Some((key, value.as_str()?))) {
        types.retain(|(known, _)| known != key);
        types.push((key.clone(), value.to_string()));
    }
    types.extend(config::deprecated_types(table));
    types
}

fn entries(table: &Table, database: Option<&str>) -> Vec<Function> {
    let functions = table
        .get("functions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    functions
        .filter_map(Value::as_table)
        .filter_map(|entry| {
            Some(Function {
                import_path: entry.get("import-path")?.as_str()?.to_string(),
                query: entry.get("query-param")?.as_str()?.to_string(),
                row: entry
                    .get("return-type-param")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                database: database.map(str::to_string),
            })
        })
        .collect()
}

fn strings(table: &Table, key: &str) -> Vec<String> {
    match table.get(key) {
        Some(Value::String(text)) => vec![text.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

fn settings(
    table: &Table,
    label: &str,
    flags: &Flags,
    dialect_flag: Option<&str>,
    (requires, environment): (Option<Version>, Version),
    base: &Option<PathBuf>,
) -> Result<FileSettings, String> {
    let text = |key: &str| table.get(key).and_then(Value::as_str);
    let choice = |key: &str| table.get(key).map(|value| value.as_str().unwrap_or(""));
    let origin = |key: &str| flags.origin(key, label);
    let untyped = match flags
        .untyped
        .as_deref()
        .or(choice("untyped"))
        .unwrap_or("skip")
    {
        "skip" => false,
        "sentinel" => true,
        _ => {
            return Err(format!(
                "{}: untyped must be 'skip' or 'sentinel'",
                origin("untyped")
            ))
        }
    };
    let Some(json_types) = JsonTypes::parse(choice("json-types").unwrap_or("typing.Any")) else {
        return Err(format!(
            "{}: json-types must be 'typing.Any', 'typing.TypedDict' or 'sqlty.JSON'",
            origin("json-types")
        ));
    };
    let import_style = text("import-style").map(str::to_string);
    if let Err(error) = ImportStyle::parse(import_style.as_deref()) {
        return Err(format!(
            "{}: {error}; use 'from sqlty import SQL [as Q]' or 'import sqlty [as sy]'",
            origin("import-style")
        ));
    }
    let preview = table
        .get("preview")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    #[expect(clippy::expect_used, reason = "the configuration checked query-format")]
    let query_format = text("query-format")
        .unwrap_or("auto")
        .parse()
        .expect("a known query-format");
    let variants = table.get("max-query-variants").and_then(Value::as_integer);
    let configured = text("python-version").and_then(config::python_version);
    let (explicit, version_from) = match (flags.python_version, configured, requires) {
        (Some(version), _, _) => (Some(version), "--python-version"),
        (None, Some(version), _) => match flags.overrides.contains_key("python-version") {
            true => (Some(version), "--config"),
            false => (Some(version), "python-version"),
        },
        (None, None, Some(version)) => (Some(version), "requires-python"),
        (None, None, None) => (None, "environment"),
    };
    let version = explicit.unwrap_or(config::supported_python(environment));
    let flagged = dialect_flag.and_then(|name| name.parse::<sqlty_sql::Dialect>().ok());
    if let (Some(dialect @ (sqlty_sql::Dialect::MARIADB | sqlty_sql::Dialect::COCKROACHDB)), true) =
        (flagged, table.contains_key("version"))
    {
        return Err(format!(
            "{}: version is not supported with --dialect {}: its function catalog names no release",
            origin("version"),
            dialect.name()
        ));
    }
    Ok(FileSettings {
        dialect: flagged.map_or_else(|| settings_dialect(table), sqlty_sql::Dialect::name),
        schema: None,
        schema_sql: None,
        schema_files: Arc::default(),
        schema_starts: Vec::new(),
        migrations_sql: None,
        migration_tool: text("migration-tool").and_then(MigrationTool::parse),
        migration_files: Arc::default(),
        types: Vec::new(),
        import_style,
        untyped,
        json_types,
        row_style: text("row-style")
            .and_then(RowStyle::parse)
            .unwrap_or_default(),
        param_types: table
            .get("param-types")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        closed_params: explicit.is_some_and(|version| version >= (3, 15)),
        rules: config::rule_entries(table.get("rules"))
            .into_iter()
            .collect(),
        variants: preview.then(|| {
            variants.map_or(MAX_QUERY_VARIANTS, |most| {
                usize::try_from(most.max(1)).unwrap_or(usize::MAX)
            })
        }),
        coerce: strings(table, "coerce-row-types").into_iter().collect(),
        functions: entries(table, None),
        format_command: strings(table, "format-command"),
        queries: strings(table, "queries"),
        query_format,
        base: base.clone(),
        version,
        version_from,
    })
}

fn schema_text(
    entries: &[String],
    base: &Path,
    files: &Shared,
    schemas: &Schemas,
) -> Option<SchemaText> {
    let (found, empty) = project::schema_files(entries, base, files).ok()?;
    for entry in empty {
        schemas.warn(format!("Schema pattern matches no files: {entry}"));
    }
    let (mut parts, mut read, mut starts) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = 0;
    for path in found {
        match files.text(&path) {
            Some(text) => {
                starts.push(at);
                at += text.len() + 1;
                let up = match up_sections(&text) {
                    Cow::Owned(up) => Some(up),
                    Cow::Borrowed(_) => None,
                };
                parts.push(up.unwrap_or(text));
                read.push(path);
            }
            None => schemas.warn(format!("Schema file not found: {}", path.display())),
        }
    }
    (!parts.is_empty()).then(|| SchemaText {
        text: parts.join("\n"),
        files: read,
        starts,
    })
}

pub(crate) fn entries_of(entries: &Value) -> Vec<String> {
    match entries {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        entry => entry.as_str().map(str::to_string).into_iter().collect(),
    }
}

fn requires_python(directory: &Path, files: &Shared) -> Option<Version> {
    let mut current = Some(files.canonical(directory));
    while let Some(folder) = current {
        let found = files
            .text(&folder.join("pyproject.toml"))
            .and_then(|text| text.parse::<Table>().ok())
            .and_then(|table| {
                let project = table.get("project")?.as_table()?;
                Some(project.get("requires-python")?.as_str()?.to_string())
            });
        if let Some(found) = found {
            return lower_bound(&found);
        }
        current = folder.parent().map(Path::to_path_buf);
    }
    None
}

fn lower_bound(requires_python: &str) -> Option<Version> {
    static BOUND: Pattern = Pattern::new(r"(?:>=|~=|==)\s*(\d+)\.(\d+)");
    BOUND
        .on(requires_python)
        .captures_iter(requires_python)
        .filter_map(|found| Some((found[1].parse().ok()?, found[2].parse().ok()?)))
        .min()
        .map(config::supported_python)
}
