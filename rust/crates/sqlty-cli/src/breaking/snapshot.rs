use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Map, Value};
use sqlty_project::{FileSettings, Function, Workspace};
use sqlty_python::index::HelperIndex;
use sqlty_python::json_types::JsonTypes;
use sqlty_python::queries::Format;
use sqlty_python::row_types::RowStyle;
use sqlty_python::rules::RuleConfig;
use sqlty_python::types::stdlib::Version;
use sqlty_sql::analyzer::{self, Schema};

use super::revision::{
    configured, folder, folder_index, index_of, parents, Against, File, Queries, Revision, Schemas,
    Types,
};

const FORMAT: u64 = 1;

type Recorded = (Arc<str>, &'static str, Types, Option<Arc<str>>);

/// A revision read back from its snapshot, limited to some paths.
pub struct Snapshot {
    /// How findings name it.
    pub label: String,
    schemas: Vec<Recorded>,
    directories: HashMap<String, Option<usize>>,
    databases: Option<HashMap<String, HashMap<String, usize>>>,
    files: Vec<File>,
    paths: HashMap<PathBuf, usize>,
    loaded: HashMap<usize, Schema>,
    index: Option<Arc<HelperIndex>>,
    folders: HashMap<PathBuf, Arc<HelperIndex>>,
    version: Version,
}

/// The snapshot of `revision`, as JSON.
pub fn save<W: std::borrow::BorrowMut<Workspace>>(
    revision: &mut Revision<W>,
) -> Result<String, String> {
    let files = revision.files()?;
    let mut schemas: Vec<Value> = Vec::new();
    let mut settings: Vec<Value> = Vec::new();
    let mut schema = |own: &FileSettings| {
        own.schema_sql.as_ref().map(|sql| {
            let mut entry = Map::new();
            entry.insert("sql".into(), Value::from(&**sql));
            entry.insert("dialect".into(), Value::from(own.dialect));
            entry.insert("types".into(), types(&own.types));
            if let Some(migrations) = own.migrations_sql.as_ref() {
                let recorded = match migrations == sql {
                    true => Value::Bool(true),
                    false => Value::from(&**migrations),
                };
                entry.insert("migrations".into(), recorded);
            }
            index(&mut schemas, Value::Object(entry))
        })
    };
    let mut entries = Vec::new();
    for file in &files {
        let own = &file.settings;
        let mut rules: Vec<_> = own.rules.iter().collect();
        rules.sort();
        let functions: Vec<Value> = own
            .functions
            .iter()
            .map(|function| {
                json!([
                    function.import_path,
                    function.query,
                    function.row,
                    function.database
                ])
            })
            .collect();
        let entry = json!({
            "dialect": own.dialect,
            "schema": schema(own),
            "import_style": own.import_style,
            "untyped": own.untyped,
            "rules": match rules.is_empty() {
                true => Value::Null,
                false => Value::Object(rules.into_iter().map(|(rule, severity)| {
                    (rule.clone(), Value::from(severity.as_str()))
                }).collect()),
            },
            "functions": functions,
            "query_format": format_name(own.query_format),
        });
        entries.push(index(&mut settings, entry));
    }
    let mut directories: BTreeSet<PathBuf> = BTreeSet::from([PathBuf::from(".")]);
    for file in &files {
        directories.extend(parents(&file.relative).map(Path::to_path_buf));
    }
    let mut by_directory = Map::new();
    let mut databases = Map::new();
    for directory in directories {
        let path = revision.root.join(&directory).join("__init__.py");
        let own = revision.workspace.borrow_mut().settings(&path)?;
        by_directory.insert(posix(&directory), schema(&own).into());
        let named = revision.workspace.borrow_mut().databases(&path)?;
        let named: Map<String, Value> = named
            .iter()
            .filter_map(|(name, settings)| Some((name.clone(), schema(settings)?.into())))
            .collect();
        databases.insert(posix(&directory), named.into());
    }
    let files: Map<String, Value> = files
        .iter()
        .zip(entries)
        .map(|(file, settings)| {
            let nested = file.nested.iter().map(|(at, name)| (posix(at), name));
            let entry = json!({
                "source": &*file.text,
                "module": file.module.as_deref().unwrap_or(""),
                "names": file.names,
                "nested": nested.collect::<BTreeMap<_, _>>(),
                "settings": settings,
            });
            (posix(&file.relative), entry)
        })
        .collect();
    let data = json!({
        "sqlty": FORMAT,
        "schemas": schemas,
        "settings": settings,
        "directories": by_directory,
        "databases": databases,
        "files": files,
    });
    Ok(serde_json::to_string_pretty(&data).unwrap_or_default() + "\n")
}

fn index(items: &mut Vec<Value>, item: Value) -> usize {
    match items.iter().position(|known| *known == item) {
        Some(at) => at,
        None => {
            items.push(item);
            items.len() - 1
        }
    }
}

fn types(types: &[(String, String)]) -> Value {
    match types.is_empty() {
        true => Value::Null,
        false => Value::Object(
            types
                .iter()
                .map(|(name, sql)| (name.clone(), Value::from(sql.as_str())))
                .collect(),
        ),
    }
}

fn posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub(crate) fn format_name(format: Format) -> &'static str {
    match format {
        Format::Auto => "auto",
        Format::Aiosql => "aiosql",
        Format::Sqlc => "sqlc",
        Format::Pugsql => "pugsql",
        Format::Pgtyped => "pgtyped",
        Format::File => "file",
    }
}

impl Snapshot {
    /// The snapshot at `path`, shown as `shown`, limited to `paths`, named `label`.
    pub fn load(
        path: &Path,
        shown: &Path,
        label: &str,
        paths: &[PathBuf],
        version: Version,
    ) -> Result<Self, String> {
        let not = |why: &str| format!("{} is not a sqlty snapshot: {why}", shown.display());
        let text = std::fs::read_to_string(path).map_err(|error| not(&error.to_string()))?;
        let data: Value = jiter::serde::from_str(&text).map_err(|error| not(&error.to_string()))?;
        if data.get("sqlty").and_then(Value::as_u64) != Some(FORMAT) {
            return Err(format!(
                "{} is not a sqlty snapshot of format {FORMAT}",
                shown.display()
            ));
        }
        let invalid = |what: &str| not(&format!("invalid {what}"));
        let get = |key: &str| data.get(key).ok_or_else(|| invalid(key));
        let dialect = |value: &Value| {
            text_of(value, "dialect")
                .and_then(|name| name.parse::<sqlty_sql::Dialect>().ok())
                .map(sqlty_sql::Dialect::name)
                .ok_or_else(|| invalid("dialect"))
        };
        let mut snapshot = Self {
            label: label.to_string(),
            schemas: Vec::new(),
            directories: HashMap::new(),
            databases: None,
            files: Vec::new(),
            paths: HashMap::new(),
            loaded: HashMap::new(),
            index: None,
            folders: HashMap::new(),
            version,
        };
        for entry in get("schemas")?
            .as_array()
            .ok_or_else(|| invalid("schemas"))?
        {
            let sql = text_of(entry, "sql").ok_or_else(|| invalid("schema"))?;
            let types = pairs(entry.get("types"));
            let sql: Arc<str> = Arc::from(sql);
            let migrations = match entry.get("migrations") {
                Some(Value::Bool(true)) => Some(Arc::clone(&sql)),
                _ => text_of(entry, "migrations").map(Arc::from),
            };
            snapshot
                .schemas
                .push((sql, dialect(entry)?, types, migrations));
        }
        let count = snapshot.schemas.len();
        let schema_index = |value: Option<&Value>| match value {
            None | Some(Value::Null) => Ok(None),
            Some(value) => position(value, count)
                .map(Some)
                .ok_or_else(|| invalid("schema index")),
        };
        let mut settings = Vec::new();
        for entry in get("settings")?
            .as_array()
            .ok_or_else(|| invalid("settings"))?
        {
            let rules: HashMap<String, String> = pairs(entry.get("rules")).into_iter().collect();
            RuleConfig::from_overrides(Some(rules.clone()))
                .map_err(|error| not(&error.to_string()))?;
            let functions = entry
                .get("functions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|function| {
                    let field = |at: usize| function.get(at).and_then(Value::as_str);
                    Some(Function {
                        import_path: field(0)?.to_string(),
                        query: field(1)?.to_string(),
                        row: field(2).map(str::to_string),
                        database: field(3).map(str::to_string),
                    })
                })
                .collect();
            let schema = schema_index(entry.get("schema"))?;
            let (schema_sql, types, migrations_sql) = match schema {
                Some(at) => {
                    let (sql, _, types, migrations) = &snapshot.schemas[at];
                    (Some(Arc::clone(sql)), types.clone(), migrations.clone())
                }
                None => (None, Vec::new(), None),
            };
            settings.push(Arc::new(FileSettings {
                dialect: dialect(entry)?,
                schema: schema.map(|at| snapshot.schema(at)).transpose()?,
                schema_sql,
                schema_files: Arc::default(),
                schema_starts: Vec::new(),
                migrations_sql,
                migration_tool: None,
                migration_files: Arc::default(),
                types,
                import_style: text_of(entry, "import_style").map(str::to_string),
                untyped: entry.get("untyped").and_then(Value::as_bool) == Some(true),
                json_types: JsonTypes::Any,
                row_style: RowStyle::Tuple,
                param_types: true,
                closed_params: false,
                rules,
                variants: None,
                coerce: HashSet::new(),
                functions,
                format_command: Vec::new(),
                queries: Vec::new(),
                query_format: text_of(entry, "query_format")
                    .and_then(|name| name.parse().ok())
                    .unwrap_or(Format::Auto),
                base: None,
                version,
                version_from: "environment",
            }));
        }
        let directories = get("directories")?
            .as_object()
            .ok_or_else(|| invalid("directories"))?;
        for (name, schema) in directories {
            let schema = schema_index(Some(schema))?;
            snapshot.directories.insert(name.clone(), schema);
        }
        if let Some(databases) = data.get("databases") {
            let databases = databases.as_object().ok_or_else(|| invalid("databases"))?;
            let mut recorded = HashMap::new();
            for (name, named) in databases {
                let named = named.as_object().ok_or_else(|| invalid("databases"))?;
                let mut schemas = HashMap::new();
                for (database, schema) in named {
                    let schema = position(schema, count).ok_or_else(|| invalid("schema index"))?;
                    schemas.insert(database.clone(), schema);
                }
                recorded.insert(name.clone(), schemas);
            }
            snapshot.databases = Some(recorded);
        }
        for (name, file) in get("files")?.as_object().ok_or_else(|| invalid("files"))? {
            let relative = PathBuf::from(name);
            let wanted = paths.iter().any(|path| {
                path == Path::new(".") || *path == relative || relative.starts_with(path)
            });
            if !wanted {
                continue;
            }
            let at = file
                .get("settings")
                .and_then(|at| position(at, settings.len()))
                .ok_or_else(|| invalid("settings index"))?;
            let module = text_of(file, "module").unwrap_or("");
            let names = file
                .get("names")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str().map(str::to_string))
                .collect();
            snapshot
                .paths
                .insert(relative.clone(), snapshot.files.len());
            snapshot.files.push(File {
                relative,
                text: Arc::from(text_of(file, "source").unwrap_or("")),
                nested: (pairs(file.get("nested")).into_iter())
                    .map(|(folder, name)| (PathBuf::from(folder), name))
                    .collect(),
                module: (!module.is_empty()).then(|| module.to_string()),
                names,
                settings: Arc::clone(&settings[at]),
            });
        }
        Ok(snapshot)
    }

    fn schema(&mut self, index: usize) -> Result<Schema, String> {
        if let Some(schema) = self.loaded.get(&index) {
            return Ok(Arc::clone(schema));
        }
        let (sql, dialect, types, _) = &self.schemas[index];
        let schema = sqlty_project::load_schema(sql, dialect, types)?;
        self.loaded.insert(index, Arc::clone(&schema));
        Ok(schema)
    }

    fn schema_index(&self, relative: &Path) -> Option<usize> {
        if let Some(file) = self.paths.get(relative).map(|&at| &self.files[at]) {
            let sql = file.settings.schema_sql.as_ref()?;
            return self
                .schemas
                .iter()
                .position(|(text, ..)| Arc::ptr_eq(text, sql));
        }
        parents(relative)
            .find_map(|directory| self.directories.get(&posix(directory)))
            .copied()
            .flatten()
    }
}

fn text_of<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn position(value: &Value, count: usize) -> Option<usize> {
    let at = usize::try_from(value.as_u64()?).ok()?;
    (at < count).then_some(at)
}

fn pairs(value: Option<&Value>) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = value
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string())))
        .collect();
    found.sort();
    found
}

impl Queries for Snapshot {
    fn files(&mut self) -> Result<Vec<File>, String> {
        Ok(self
            .files
            .iter()
            .map(|file| File {
                relative: file.relative.clone(),
                text: Arc::clone(&file.text),
                module: file.module.clone(),
                names: file.names.clone(),
                nested: file.nested.clone(),
                settings: Arc::clone(&file.settings),
            })
            .collect())
    }

    fn helpers(&mut self, file: &File) -> Arc<HelperIndex> {
        let index = match &self.index {
            Some(index) => Arc::clone(index),
            None => {
                let index = index_of(&self.files, self.version);
                self.index = Some(Arc::clone(&index));
                index
            }
        };
        let (files, version) = (&self.files, self.version);
        match (file.settings.functions.is_empty(), folder(file)) {
            (true, None) => index,
            (true, Some(folder)) => Arc::clone(
                (self.folders.entry(folder.to_path_buf()))
                    .or_insert_with(|| folder_index(&index, files, folder, version)),
            ),
            (false, None) => configured(&index, &file.settings),
            (false, Some(folder)) => {
                folder_index(&configured(&index, &file.settings), files, folder, version)
            }
        }
    }
}

impl Schemas for Snapshot {
    fn against(&mut self, relative: &Path, own: &FileSettings) -> Result<Against, String> {
        let index = self.schema_index(relative);
        self.against_schema(index, own)
    }

    fn database(
        &mut self,
        directory: &Path,
        name: &str,
        own: &FileSettings,
    ) -> Result<Against, String> {
        let probe = directory.join("_");
        let Some(databases) = &self.databases else {
            return match name == analyzer::DEFAULT {
                true => self.against(&probe, own),
                false => Ok(Against::none(own)),
            };
        };
        let named = parents(&probe).find_map(|at| databases.get(&posix(at)));
        let index = named.and_then(|named| named.get(name)).copied();
        self.against_schema(index, own)
    }
}

impl Snapshot {
    fn against_schema(
        &mut self,
        index: Option<usize>,
        own: &FileSettings,
    ) -> Result<Against, String> {
        let Some(index) = index else {
            return Ok(Against::none(own));
        };
        let schema = self.schema(index)?;
        let (sql, dialect, types, migrations) = &self.schemas[index];
        Ok(Against {
            key: (Some(Arc::clone(sql)), dialect, types.clone()),
            schema: Some(schema),
            migrations: migrations.clone(),
        })
    }
}
