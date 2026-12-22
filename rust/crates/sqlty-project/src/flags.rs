use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use sqlty_python::config;
use sqlty_python::project::{self, normalized, Discovery, Files, FindError, Listing};
use sqlty_python::rules::{Group, Rule};
use sqlty_python::types::stdlib::Version;
use toml::{Table, Value};

use crate::files::Shared;

/// Which configuration a directory reads.
#[derive(Clone, Debug, Default)]
pub enum Configs {
    /// The nearest configuration file of each directory.
    #[default]
    Nearest,
    /// None: the defaults and the flags.
    Isolated,
    /// One file for every directory, named in messages as `label`; its paths are relative
    /// to the current directory.
    File {
        /// Its validated table.
        table: Table,
        /// How messages name it.
        label: String,
    },
}

/// The command line's settings over the configuration files.
#[derive(Clone, Debug, Default)]
pub struct Flags {
    /// Which configuration each directory reads.
    pub configs: Configs,
    /// The `-c` assignments, validated; `schema` and `migrations` are taken out into
    /// [`Flags::schema`] and [`Flags::migrations`], the discovery keys by
    /// [`Flags::take_discovery`].
    pub overrides: Table,
    /// `--error/--warn/--ignore`, the last flag of a rule winning.
    pub severities: Vec<(String, String)>,
    /// `--schema`, or `-c schema`: schema entries for every file, relative to `cwd`.
    pub schema: Option<Value>,
    /// `--migrations`, or `-c migrations`: migration entries for every file, relative to `cwd`.
    pub migrations: Option<Value>,
    /// `--dialect`.
    pub dialect: Option<String>,
    /// `--untyped`.
    pub untyped: Option<String>,
    /// `--python-version`.
    pub python_version: Option<Version>,
    /// The current directory, absolute.
    pub cwd: PathBuf,
}

pub(crate) struct Loaded {
    pub table: Table,
    pub base: Option<PathBuf>,
    pub label: String,
}

impl Flags {
    /// The flags of a command line in `cwd`: `config_file` is loaded, `assignments` (`-c`)
    /// merged and validated, `severities` checked against the rules.
    pub fn new(
        cwd: &Path,
        config_file: Option<&Path>,
        isolated: bool,
        assignments: &[String],
        severities: Vec<(String, String)>,
        files: &Shared,
    ) -> Result<Self, String> {
        let configs = match (isolated, config_file) {
            (true, _) => Configs::Isolated,
            (false, Some(file)) => Configs::File {
                table: config_file_table(file, cwd, files)?,
                label: file.display().to_string(),
            },
            (false, None) => Configs::Nearest,
        };
        let mut overrides = parse_overrides(assignments)?;
        let schema = overrides.remove("schema");
        let migrations = overrides.remove("migrations");
        for (rule, severity) in &severities {
            if Rule::parse(rule).is_none() && Group::parse(rule).is_none() {
                let mut names: Vec<&str> = Rule::ALL.iter().map(|rule| rule.name()).collect();
                names.extend(Group::KEYS.map(|(key, _)| key));
                return Err(format!(
                    "--{severity}: unknown rule '{rule}'{}; run `sqlty rule` for the list",
                    config::suggest(rule, &names)
                ));
            }
        }
        Ok(Self {
            configs,
            overrides,
            severities,
            schema,
            migrations,
            cwd: cwd.to_path_buf(),
            ..Self::default()
        })
    }

    /// Takes `exclude`, `extend-exclude` and `respect-gitignore` out of the `-c` overrides:
    /// they choose which files are read, not how a file is checked.
    pub fn take_discovery(&mut self) -> Table {
        ["exclude", "extend-exclude", "respect-gitignore"]
            .into_iter()
            .filter_map(|key| Some((key.to_string(), self.overrides.remove(key)?)))
            .collect()
    }

    /// The discovery keys of `--config-file`, which hold for every directory; `None`
    /// without one.
    pub fn fixed_discovery(&self) -> Option<Table> {
        let Configs::File { table, .. } = &self.configs else {
            return None;
        };
        Some(
            ["exclude", "extend-exclude", "respect-gitignore"]
                .into_iter()
                .filter_map(|key| Some((key.to_string(), table.get(key)?.clone())))
                .collect(),
        )
    }

    pub(crate) fn rules(&self) -> Vec<(String, String)> {
        let mut rules = config::rule_entries(self.overrides.get("rules"));
        rules.extend(self.severities.iter().cloned());
        rules
    }

    pub(crate) fn origin(&self, key: &str, label: &str) -> String {
        if self.overrides.contains_key(key) {
            "--config".to_string()
        } else {
            label.to_string()
        }
    }

    /// The path `key` (`python`, `baseline`) of the configuration of `directory`, made
    /// absolute against the directory of the file that sets it (`--config` against the
    /// current directory).
    pub fn path(
        &self,
        key: &str,
        directory: &Path,
        discovery: &Discovery,
    ) -> Result<Option<PathBuf>, String> {
        let loaded = self.load(directory, discovery, &mut |_| {})?;
        let Some(path) = loaded.table.get(key).and_then(Value::as_str) else {
            return Ok(None);
        };
        let base = match self.overrides.contains_key(key) {
            true => &self.cwd,
            false => loaded.base.as_ref().unwrap_or(&self.cwd),
        };
        Ok(Some(normalized(&base.join(path))))
    }

    /// The path `key` of the configurations of `directories`; an error when they differ.
    pub fn common_path(
        &self,
        key: &str,
        directories: &[PathBuf],
        discovery: &Discovery,
    ) -> Result<Option<PathBuf>, String> {
        let mut chosen = None;
        for directory in directories {
            let found = self.path(key, &normalized(directory), discovery)?;
            match &chosen {
                None => chosen = Some(found),
                Some(known) if *known == found => {}
                Some(_) => {
                    return Err(format!(
                        "the paths configure different {key} values; check them separately \
                         or pass --{key}"
                    ))
                }
            }
        }
        Ok(chosen.flatten())
    }

    pub(crate) fn load(
        &self,
        directory: &Path,
        discovery: &Discovery,
        warn: &mut dyn FnMut(String),
    ) -> Result<Loaded, String> {
        let mut loaded = match &self.configs {
            Configs::Isolated => Loaded {
                table: Table::new(),
                base: None,
                label: "--isolated".to_string(),
            },
            Configs::File { table, label } => Loaded {
                table: table.clone(),
                base: Some(self.cwd.clone()),
                label: label.clone(),
            },
            Configs::Nearest => match discovery.find(&normalized(directory)) {
                Ok(Some(found)) => Loaded {
                    base: found.file.parent().map(Path::to_path_buf),
                    label: found.file.display().to_string(),
                    table: found.config.table.clone(),
                },
                Ok(None) => Loaded {
                    table: Table::new(),
                    base: None,
                    label: "pyproject.toml".to_string(),
                },
                Err(FindError::Syntax(error)) => {
                    warn(format!("Failed to parse {error}"));
                    Loaded {
                        table: Table::new(),
                        base: None,
                        label: "pyproject.toml".to_string(),
                    }
                }
                Err(error) => return Err(error.to_string()),
            },
        };
        for (key, value) in &self.overrides {
            if key != "rules" {
                loaded.table.insert(key.clone(), value.clone());
            }
        }
        let mut rules = match loaded.table.remove("rules") {
            Some(Value::Table(own)) => own,
            _ => Table::new(),
        };
        for (rule, value) in self.rules() {
            let value = Value::String(value);
            let entry = match rule.split_once('.') {
                Some((rule, key)) => (
                    rule.to_string(),
                    Value::Table(Table::from_iter([(key.to_string(), value)])),
                ),
                None => (rule, value),
            };
            config::merge_rules(&mut rules, Table::from_iter([entry]));
        }
        if !rules.is_empty() {
            loaded
                .table
                .insert("rules".to_string(), Value::Table(rules));
        }
        Ok(loaded)
    }
}

fn config_file_table(file: &Path, cwd: &Path, files: &Shared) -> Result<Table, String> {
    let path = if file.is_absolute() {
        file.to_path_buf()
    } else {
        cwd.join(file)
    };
    if files.text(&path).is_none() {
        let directory = !matches!(files.list(&path), Listing::Missing);
        return Err(match directory {
            true => format!("config path is not a file: {}", file.display()),
            false => format!("config file does not exist: {}", file.display()),
        });
    }
    project::load_file(&files.canonical(&path), cwd, files)
        .map(|config| config.table)
        .map_err(|error| error.to_string())
}

/// `-c/--config` TOML assignments as one table, later ones winning and tables merged key
/// by key, validated as `[tool.sqlty]` is.
pub fn parse_overrides(assignments: &[String]) -> Result<Table, String> {
    let mut merged = Table::new();
    for assignment in assignments {
        if !assignment.contains('=') {
            return Err(format!(
                "--config expects a TOML assignment such as 'dialect = \"mysql\"', got \
                 {}; use --config-file for a file",
                repr(assignment)
            ));
        }
        let table: Table = assignment.parse().map_err(|error: toml::de::Error| {
            format!(
                "--config {}: {}; quote strings, as in -c 'dialect = \"mysql\"', \
                 or use --config-file for a file",
                repr(assignment),
                error.message().trim_end()
            )
        })?;
        merge(&mut merged, table);
    }
    config::validate(merged, "--config")
        .map(|config| config.table)
        .map_err(|error| error.to_string())
}

fn merge(target: &mut Table, update: Table) {
    for (key, value) in update {
        match (target.get_mut(&key), value) {
            (Some(Value::Table(own)), Value::Table(value)) => merge(own, value),
            (_, value) => {
                target.insert(key, value);
            }
        }
    }
}

/// `text` as Python's `repr` spells a string.
pub fn repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for char in text.chars() {
        match char {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            char if char == quote => {
                out.push('\\');
                out.push(char);
            }
            char if char.is_control() => {
                let _ = write!(out, "\\x{:02x}", char as u32);
            }
            char => out.push(char),
        }
    }
    out.push(quote);
    out
}
