//! The `[tool.sqlty]` table: read from a configuration file's bytes and validated, so every
//! host reports an unknown key, rule or severity with the same message.
//!
//! The host finds the file (the nearest of [`CONFIG_FILES`]) and reads it; this crate
//! never touches the filesystem and needs no host language's parser. [`load`] picks the
//! sqlty table of a native file (`pyproject.toml`, `Cargo.toml`) and [`validate`] checks
//! it, returning the table with its TOML keys. A host checks what only it can read, such
//! as the Python type expressions of `types`.
//!
//! ```
//! use sqlty_config::{load, LoadError};
//!
//! let config = load(b"[tool.sqlty]\ndialect = \"mysql\"\n", "pyproject.toml", "pyproject.toml", true)
//!     .unwrap()
//!     .unwrap();
//! assert_eq!(config.table["dialect"].as_str(), Some("mysql"));
//!
//! let typo = load(b"dialet = \"mysql\"\n", "sqlty.toml", "sqlty.toml", true).unwrap_err();
//! assert!(matches!(typo, LoadError::Invalid(_)));
//! assert!(typo.to_string().contains("did you mean 'dialect'?"));
//! ```

use toml::{Table, Value};

use sqlty_rules::{Group, Rule, Severity};
use sqlty_sql::analyzer::Versions;
use sqlty_sql::migrations::MigrationTool;
use sqlty_sql::Dialect;

/// The files a host looks for in each directory, in this order; the closest one with a
/// sqlty table wins.
pub const CONFIG_FILES: [&str; 3] = ["sqlty.toml", "pyproject.toml", "Cargo.toml"];

/// Keys of `[tool.sqlty]` that are not file discovery; see also [`DISCOVERY_KEYS`].
pub const TOOL_KEYS: [&str; 28] = [
    "dialect",
    "version",
    "driver",
    "python",
    "python-version",
    "schema",
    "migrations",
    "migration-tool",
    "queries",
    "query-format",
    "rules",
    "overrides",
    "import-style",
    "untyped",
    "json-types",
    "param-types",
    "row-style",
    "preview",
    "max-query-variants",
    "coerce-row-types",
    "functions",
    "types",
    "deprecated-columns",
    "tenancy",
    "format-command",
    "extend",
    "databases",
    "baseline",
];

/// The values `row-style` takes.
pub const ROW_STYLES: [&str; 5] = ["tuple", "namedtuple", "typeddict", "dataclass", "pydantic"];

/// The values `python-version` takes: the Python versions sqlty reads sources as
/// (adr/0025).
pub const PYTHON_VERSIONS: [&str; 4] = ["3.12", "3.13", "3.14", "3.15"];

/// `(major, minor)` of a `python-version` value, `None` unless it is one of
/// [`PYTHON_VERSIONS`].
pub fn python_version(value: &str) -> Option<(u8, u8)> {
    PYTHON_VERSIONS.contains(&value).then_some(())?;
    let (major, minor) = value.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// `version` within [`PYTHON_VERSIONS`]: an older one reads as the oldest, a newer one
/// as the newest.
pub fn supported_python(version: (u8, u8)) -> (u8, u8) {
    version.clamp((3, 12), (3, 15))
}

/// The values `query-format` takes.
pub const QUERY_FORMATS: [&str; 6] = ["auto", "aiosql", "sqlc", "pugsql", "pgtyped", "file"];

/// Keys of `[tool.sqlty]` that pick the files to process.
pub const DISCOVERY_KEYS: [&str; 3] = ["exclude", "extend-exclude", "respect-gitignore"];

/// Keys of a `[[tool.sqlty.functions]]` entry.
pub const FUNCTION_KEYS: [&str; 3] = ["import-path", "query-param", "return-type-param"];

/// Keys of a `[[tool.sqlty.overrides]]` entry.
pub const OVERRIDE_KEYS: [&str; 3] = ["include", "exclude", "rules"];

/// Keys of a `[tool.sqlty.databases.NAME]` table: what names a catalog, and the files it
/// applies to. The rest of `[tool.sqlty]` is shared by every database.
pub const DATABASE_KEYS: [&str; 13] = [
    "dialect",
    "version",
    "schema",
    "migrations",
    "migration-tool",
    "queries",
    "query-format",
    "rules",
    "types",
    "deprecated-columns",
    "functions",
    "include",
    "exclude",
];

const REMOVED_KEYS: [(&str, &str); 1] = [(
    "type-modules",
    "removed, since `check` reads row types from source and never imports a module",
)];

/// A validated sqlty table.
#[derive(Debug, PartialEq)]
pub struct Config {
    /// The table with its TOML keys; every `overrides` entry has `include`, `exclude` and
    /// `rules`, and `functions` keeps only the entries with `import-path` and `query-param`.
    pub table: Table,
    /// The `functions` entries left out, rendered as TOML, for the host to warn about.
    pub skipped_functions: Vec<String>,
}

/// A key, rule, severity or value the configuration cannot have; the message names the
/// source.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidConfig(pub String);

/// Why a configuration file could not be loaded.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    /// The file is not UTF-8 or not TOML.
    #[error("{0}")]
    Syntax(String),
    /// The table is invalid, or a required native file has none.
    #[error(transparent)]
    Invalid(#[from] InvalidConfig),
}

/// Load the sqlty table of a file called `file_name`, which `source` names in messages.
///
/// `pyproject.toml` holds it in `[tool.sqlty]`, `Cargo.toml` in `[package.metadata.sqlty]`
/// or else `[workspace.metadata.sqlty]`; any other file holds it at the top level. A native
/// file without the table is `Ok(None)`, or an error when `required`.
pub fn load(
    data: &[u8],
    file_name: &str,
    source: &str,
    required: bool,
) -> Result<Option<Config>, LoadError> {
    let syntax = |message: String| LoadError::Syntax(format!("{source}: {message}"));
    let text = std::str::from_utf8(data).map_err(|error| syntax(error.to_string()))?;
    let mut document: Table = text
        .parse()
        .map_err(|error: toml::de::Error| syntax(error.to_string()))?;
    let paths: &[&[&str]] = match file_name {
        "pyproject.toml" => &[&["tool", "sqlty"]],
        "Cargo.toml" => &[
            &["package", "metadata", "sqlty"],
            &["workspace", "metadata", "sqlty"],
        ],
        _ => return Ok(Some(validate(document, source)?)),
    };
    for path in paths {
        if let Some(table) = take(&mut document, path) {
            return Ok(Some(validate(table, source)?));
        }
    }
    if !required {
        return Ok(None);
    }
    let tables: Vec<String> = paths
        .iter()
        .map(|path| format!("[{}]", path.join(".")))
        .collect();
    Err(InvalidConfig(format!("{source}: no {} table", tables.join(" or "))).into())
}

/// Check a sqlty table: unknown keys, rules and severities (with the closest name
/// suggested) and values of the wrong type are errors.
pub fn validate(mut table: Table, source: &str) -> Result<Config, InvalidConfig> {
    let fail = |message: String| Err(InvalidConfig(format!("{source}: {message}")));
    let named = |message: String| InvalidConfig(format!("{source}: {message}"));
    let keys: Vec<&str> = TOOL_KEYS.iter().chain(&DISCOVERY_KEYS).copied().collect();
    for key in table.keys() {
        if let Some((_, why)) = REMOVED_KEYS.iter().find(|(removed, _)| removed == key) {
            return fail(format!("unknown key '{key}' in [tool.sqlty]: {why}"));
        }
        if !keys.contains(&key.as_str()) {
            return fail(format!(
                "unknown key '{key}' in [tool.sqlty]{}; expected one of: {}",
                suggest(key, &keys),
                keys.join(", ")
            ));
        }
    }
    for key in ["param-types", "preview", "respect-gitignore"] {
        if table.get(key).is_some_and(|value| !value.is_bool()) {
            return fail(format!("[tool.sqlty] {key} must be true or false"));
        }
    }
    if table
        .get("max-query-variants")
        .is_some_and(|limit| limit.as_integer().is_none_or(|limit| limit < 1))
    {
        return fail("[tool.sqlty] max-query-variants must be a positive integer".into());
    }
    for key in [
        "dialect",
        "version",
        "import-style",
        "extend",
        "python",
        "baseline",
    ] {
        if table.get(key).is_some_and(|value| !value.is_str()) {
            return fail(format!("[tool.sqlty] {key} must be a string"));
        }
    }
    if table.get("row-style").is_some_and(|style| {
        !style
            .as_str()
            .is_some_and(|style| ROW_STYLES.contains(&style))
    }) {
        return fail(format!(
            "[tool.sqlty] row-style must be one of: {}",
            ROW_STYLES.join(", ")
        ));
    }
    if table
        .get("python-version")
        .is_some_and(|version| version.as_str().and_then(python_version).is_none())
    {
        return fail(format!(
            "[tool.sqlty] python-version must be one of: {}",
            PYTHON_VERSIONS.join(", ")
        ));
    }
    if table
        .get("migration-tool")
        .is_some_and(|tool| tool.as_str().and_then(MigrationTool::parse).is_none())
    {
        return fail(format!(
            "[tool.sqlty] migration-tool must be one of: {}",
            MigrationTool::NAMES.join(", ")
        ));
    }
    let drivers: Vec<&str> = sqlty_drivers::valued(sqlty_drivers::Language::Python)
        .map(|d| d.name)
        .collect();
    if table
        .get("driver")
        .is_some_and(|driver| !driver.as_str().is_some_and(|name| drivers.contains(&name)))
    {
        return fail(format!(
            "[tool.sqlty] driver must be one of: {}",
            drivers.join(", ")
        ));
    }
    if let Some(dialect) = table.get("dialect").and_then(Value::as_str) {
        if dialect.parse::<Dialect>().is_err() {
            return fail(format!(
                "[tool.sqlty] unknown dialect '{dialect}'{}; expected one of: {}",
                suggest(dialect, &Dialect::NAMES),
                Dialect::NAMES.join(", ")
            ));
        }
    }
    if let Some(Err(error)) = table
        .get("version")
        .and_then(Value::as_str)
        .map(str::parse::<Versions>)
    {
        return fail(format!("[tool.sqlty] {error}"));
    }
    let dialect = table
        .get("dialect")
        .and_then(Value::as_str)
        .map(str::parse::<Dialect>);
    if let (Some(_), Some(Ok(dialect @ (Dialect::MARIADB | Dialect::COCKROACHDB)))) =
        (table.get("version"), dialect)
    {
        return fail(format!(
            "[tool.sqlty] version is not supported with dialect {}: its function catalog names no release",
            dialect.name()
        ));
    }
    for key in ["schema", "migrations", "queries"] {
        if table
            .get(key)
            .is_some_and(|value| !value.is_str() && !is_strings(value))
        {
            return fail(format!(
                "[tool.sqlty] {key} must be a path or a list of paths"
            ));
        }
    }
    if let Some(format) = table.get("query-format") {
        match format.as_str() {
            Some(name) if QUERY_FORMATS.contains(&name) => {}
            Some(name) => {
                return fail(format!(
                    "[tool.sqlty] unknown query-format '{name}'{}; expected one of: {}",
                    suggest(name, &QUERY_FORMATS),
                    QUERY_FORMATS.join(", ")
                ))
            }
            None => return fail("[tool.sqlty] query-format must be a string".into()),
        }
    }
    if let Some(rules) = table.get("rules") {
        check_rules(rules, "[tool.sqlty] rules", "[tool.sqlty.rules]").map_err(named)?;
    }
    if let Some(overrides) = table.get_mut("overrides") {
        let Some(overrides) = overrides
            .as_array_mut()
            .filter(|o| o.iter().all(Value::is_table))
        else {
            return fail("[tool.sqlty] overrides must be an array of tables".into());
        };
        for entry in overrides.iter_mut().filter_map(Value::as_table_mut) {
            if let Some(key) = entry
                .keys()
                .find(|key| !OVERRIDE_KEYS.contains(&key.as_str()))
            {
                return fail(format!(
                    "unknown key '{key}' in [[tool.sqlty.overrides]]{}; expected one of: {}",
                    suggest(key, &OVERRIDE_KEYS),
                    OVERRIDE_KEYS.join(", ")
                ));
            }
            for key in ["include", "exclude"] {
                if !is_strings(entry.entry(key).or_insert_with(|| Value::Array(vec![]))) {
                    return fail(format!(
                        "[[tool.sqlty.overrides]] {key} must be a list of glob strings"
                    ));
                }
            }
            let rules = entry
                .entry("rules")
                .or_insert_with(|| Value::Table(Table::new()));
            check_rules(
                rules,
                "[[tool.sqlty.overrides]] rules",
                "[tool.sqlty.overrides.rules]",
            )
            .map_err(named)?;
        }
    }
    let mut skipped_functions = vec![];
    if let Some(databases) = table.get_mut("databases") {
        let Some(databases) = databases
            .as_table_mut()
            .filter(|d| d.values().all(Value::is_table))
        else {
            return fail("[tool.sqlty] databases must be a table of tables".into());
        };
        for (name, entry) in databases
            .iter_mut()
            .filter_map(|(name, database)| Some((name, database.as_table_mut()?)))
        {
            let place = format!("[tool.sqlty.databases.{name}]");
            if name == "default"
                || name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return fail(format!(
                    "{place}: a database name is letters, digits, '-' and '_', and not 'default'"
                ));
            }
            if let Some(key) = entry
                .keys()
                .find(|key| !DATABASE_KEYS.contains(&key.as_str()))
            {
                return fail(format!(
                    "unknown key '{key}' in {place}{}; expected one of: {}",
                    suggest(key, &DATABASE_KEYS),
                    DATABASE_KEYS.join(", ")
                ));
            }
            let mut globs = Table::new();
            for key in ["include", "exclude"] {
                let value = entry.remove(key).unwrap_or(Value::Array(vec![]));
                if !is_strings(&value) {
                    return fail(format!("{place} {key} must be a list of glob strings"));
                }
                globs.insert(key.into(), value);
            }
            let checked = validate(std::mem::take(entry), source).map_err(|error| {
                InvalidConfig(
                    error
                        .0
                        .replace("[tool.sqlty.", &format!("[tool.sqlty.databases.{name}."))
                        .replace("[tool.sqlty]", &place),
                )
            })?;
            skipped_functions.extend(checked.skipped_functions);
            *entry = checked.table;
            entry.extend(globs);
        }
    }
    if let Some(functions) = table.remove("functions") {
        let Value::Array(functions) = functions else {
            return fail("[tool.sqlty] functions must be an array of tables".into());
        };
        let mut kept = vec![];
        for function in functions {
            let Some(entry) = function.as_table() else {
                skipped_functions.push(function.to_string());
                continue;
            };
            for (key, value) in entry {
                if !FUNCTION_KEYS.contains(&key.as_str()) {
                    return fail(format!(
                        "unknown key '{key}' in [[tool.sqlty.functions]]{}; expected one of: {}",
                        suggest(key, &FUNCTION_KEYS),
                        FUNCTION_KEYS.join(", ")
                    ));
                }
                if !value.is_str() {
                    return fail(format!("[[tool.sqlty.functions]] {key} must be a string"));
                }
            }
            if entry.contains_key("import-path") && entry.contains_key("query-param") {
                kept.push(function);
            } else {
                skipped_functions.push(function.to_string());
            }
        }
        if !kept.is_empty() {
            table.insert("functions".into(), Value::Array(kept));
        }
    }
    if let Some(columns) = table.get("deprecated-columns") {
        check_deprecated(columns).map_err(named)?;
    }
    if let Some(tenancy) = table.get("tenancy") {
        check_tenancy(tenancy).map_err(named)?;
    }
    if table.get("types").is_some_and(|types| {
        types
            .as_table()
            .is_none_or(|types| !types.values().all(Value::is_str))
    }) {
        return fail(
            "[tool.sqlty] types must be a table of SQL type or table.column = Python type, \
             such as DATE = \"datetime.date\""
                .into(),
        );
    }
    if table
        .get("format-command")
        .is_some_and(|command| !is_strings(command))
    {
        return fail(
            "[tool.sqlty] format-command must be a list of strings, such as [\"ruff\", \"format\"]"
                .into(),
        );
    }
    if table
        .get("coerce-row-types")
        .is_some_and(|names| !is_strings(names))
    {
        return fail(
            "[tool.sqlty] coerce-row-types must be a list of row type names, such as [\"app.rows.User\"]"
                .into(),
        );
    }
    for key in ["exclude", "extend-exclude"] {
        if table.get(key).is_some_and(|globs| !is_strings(globs)) {
            return fail(format!("[tool.sqlty] {key} must be a list of glob strings"));
        }
    }
    Ok(Config {
        table,
        skipped_functions,
    })
}

fn check_rules(rules: &Value, key: &str, place: &str) -> Result<(), String> {
    let Some(rules) = rules.as_table() else {
        return Err(format!("{key} must be a table of rule = severity"));
    };
    let mut names: Vec<&str> = Rule::ALL.iter().map(|rule| rule.name()).collect();
    names.extend(Group::KEYS.map(|(key, _)| key));
    for (rule, value) in rules {
        if Rule::parse(rule).is_none() && Group::parse(rule).is_none() {
            return Err(format!(
                "unknown rule '{rule}' in {place}{}; run `sqlty rule` for the list",
                suggest(rule, &names)
            ));
        }
        let options = match rule.as_str() {
            "missing-lock-timeout" => &["severity", "max"][..],
            _ => &["severity"][..],
        };
        let severity = match value.as_table() {
            Some(table) => {
                if let Some(key) = table.keys().find(|key| !options.contains(&key.as_str())) {
                    return Err(format!(
                        "unknown key '{key}' in {}.{rule}]; expected one of: {}",
                        place.trim_end_matches(']'),
                        options.join(", ")
                    ));
                }
                if let Some(max) = table.get("max").filter(|max| {
                    max.as_str()
                        .and_then(sqlty_sql::migrations::lock_timeout_ms)
                        .is_none()
                }) {
                    let max = max
                        .as_str()
                        .map_or_else(|| max.to_string(), |s| format!("'{s}'"));
                    return Err(format!(
                        "invalid max {max} for rule '{rule}' in {place}; expected a duration such as '2s'"
                    ));
                }
                table.get("severity")
            }
            None => Some(value),
        };
        if let Some(severity) = severity.filter(|s| s.as_str().and_then(Severity::parse).is_none())
        {
            let severity = severity
                .as_str()
                .map_or_else(|| severity.to_string(), |s| format!("'{s}'"));
            return Err(format!(
                "invalid severity {severity} for rule '{rule}' in {place}; expected one of: error, warn, ignore"
            ));
        }
    }
    Ok(())
}

/// The settings `over` laid on those of `under`, which they win over: the tables of
/// `rules`, `types`, `deprecated-columns` and `databases` entry by entry, `types` with
/// those of `over` first.
///
/// ```
/// use sqlty_config::merge;
///
/// let mut under = "types = { DATE = 'str', UUID = 'str' }".parse().unwrap();
/// merge(&mut under, "types = { 't.id' = 'app.Id', UUID = 'app.Uuid' }".parse().unwrap());
/// let types = "types = { 't.id' = 'app.Id', UUID = 'app.Uuid', DATE = 'str' }";
/// assert_eq!(under.to_string(), types.parse::<toml::Table>().unwrap().to_string());
/// ```
pub fn merge(under: &mut Table, over: Table) {
    for (key, value) in over {
        match (key.as_str(), under.get_mut(&key), value) {
            ("rules", Some(Value::Table(under)), Value::Table(over)) => merge_rules(under, over),
            ("types", Some(Value::Table(under)), Value::Table(mut over)) => {
                for (name, python) in std::mem::take(under) {
                    over.entry(name).or_insert(python);
                }
                *under = over;
            }
            ("deprecated-columns" | "databases", Some(Value::Table(under)), Value::Table(over)) => {
                under.extend(over);
            }
            (_, _, value) => {
                under.insert(key, value);
            }
        }
    }
}

/// `over` merged into the `rules` table `under`, rule by rule: a severity, plain or in
/// `severity`, keeps the options `under` gives the rule, and an option keeps its severity.
///
/// Example:
///
/// ```
/// use sqlty_config::merge_rules;
///
/// let mut under: toml::Table = "[missing-lock-timeout]\nmax = '2s'".parse().unwrap();
/// merge_rules(&mut under, "missing-lock-timeout = 'error'".parse().unwrap());
/// assert_eq!(under.to_string(), "[missing-lock-timeout]\nmax = \"2s\"\nseverity = \"error\"\n");
/// ```
pub fn merge_rules(under: &mut Table, over: Table) {
    let options = |value: Value| match value {
        Value::Table(options) => options,
        severity => Table::from_iter([("severity".to_string(), severity)]),
    };
    for (rule, value) in over {
        let merged = match under.remove(&rule) {
            Some(Value::Table(mut own)) => {
                own.extend(options(value));
                Value::Table(own)
            }
            Some(severity) if value.is_table() => {
                let mut own = options(severity);
                own.extend(options(value));
                Value::Table(own)
            }
            _ => value,
        };
        under.insert(rule, merged);
    }
}

/// The entries of a checked `rules` table as hosts pass them, rule to severity: a rule's
/// table gives its `severity`, and its `max` as `missing-lock-timeout.max`.
pub fn rule_entries(rules: Option<&Value>) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for (rule, value) in rules.and_then(Value::as_table).into_iter().flatten() {
        let Some(table) = value.as_table() else {
            entries.extend(
                value
                    .as_str()
                    .map(|severity| (rule.clone(), severity.to_string())),
            );
            continue;
        };
        for (key, value) in table {
            let name = match key.as_str() {
                "severity" => rule.clone(),
                _ => format!("{rule}.{key}"),
            };
            entries.extend(value.as_str().map(|value| (name, value.to_string())));
        }
    }
    entries
}

/// Keys of a `[tool.sqlty.deprecated-columns]` entry.
pub const DEPRECATED_KEYS: [&str; 2] = ["use", "remove-after"];

fn check_deprecated(columns: &Value) -> Result<(), String> {
    let place = "[tool.sqlty.deprecated-columns]";
    let Some(columns) = columns.as_table() else {
        return Err(format!(
            "{place} must be a table of table.column = {{ use = \"column\", remove-after = \"date\" }}"
        ));
    };
    for (key, entry) in columns {
        if !key.contains('.') {
            return Err(format!("{place} '{key}' must be table.column"));
        }
        let Some(entry) = entry.as_table() else {
            return Err(format!(
                "{place} '{key}' must be a table of use and remove-after"
            ));
        };
        for (option, value) in entry {
            if !DEPRECATED_KEYS.contains(&option.as_str()) {
                return Err(format!(
                    "unknown key '{option}' in {place} '{key}'{}; expected one of: {}",
                    suggest(option, &DEPRECATED_KEYS),
                    DEPRECATED_KEYS.join(", ")
                ));
            }
            if !value.is_str() {
                return Err(format!("{place} '{key}' {option} must be a string"));
            }
        }
    }
    Ok(())
}

/// Keys of `[tool.sqlty.tenancy]`.
pub const TENANCY_KEYS: [&str; 4] = ["table", "exclude", "columns", "session-functions"];

fn check_tenancy(tenancy: &Value) -> Result<(), String> {
    let place = "[tool.sqlty.tenancy]";
    let Some(tenancy) = tenancy.as_table() else {
        return Err(format!(
            "{place} must be a table of table, exclude, columns and session-functions"
        ));
    };
    for (key, value) in tenancy {
        if !TENANCY_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "unknown key '{key}' in {place}{}; expected one of: {}",
                suggest(key, &TENANCY_KEYS),
                TENANCY_KEYS.join(", ")
            ));
        }
        let named = |name: &str| !name.is_empty() && !name.contains(['\t', ',']);
        let names = || value.as_array().into_iter().flatten().map(Value::as_str);
        let listed = |valid: &dyn Fn(&str) -> bool| {
            value.is_array() && names().all(|name| name.is_some_and(valid))
        };
        match key.as_str() {
            "table" if !value.as_str().is_some_and(named) => {
                return Err(format!("{place} table must name the tenant table"));
            }
            "session-functions" if !listed(&named) => {
                return Err(format!("{place} {key} must be a list of function names"));
            }
            "exclude" | "columns" if !listed(&|name| named(name) && name.contains('.')) => {
                return Err(format!("{place} {key} must be a list of table.column"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The `deprecated-columns` and `tenancy` of a checked table as the `types` pairs
/// `TypeOverrides::new` reads.
pub fn deprecated_types(table: &Table) -> Vec<(String, String)> {
    let columns = table.get("deprecated-columns").and_then(Value::as_table);
    let mut types: Vec<(String, String)> = columns
        .into_iter()
        .flatten()
        .map(|(key, entry)| {
            let part = |name: &str| entry.get(name).and_then(Value::as_str);
            sqlty_sql::analyzer::deprecated_type(key, part("use"), part("remove-after"))
        })
        .collect();
    if let Some(tenancy) = table.get("tenancy").and_then(Value::as_table) {
        let list = |key: &str| -> Vec<&str> {
            let listed = tenancy.get(key).and_then(Value::as_array);
            listed
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect()
        };
        types.push(sqlty_sql::analyzer::tenancy_type(
            tenancy
                .get("table")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            &list("exclude"),
            &list("columns"),
            &list("session-functions"),
        ));
    }
    types
}

fn is_strings(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().all(Value::is_str))
}

fn take(document: &mut Table, path: &[&str]) -> Option<Table> {
    let (last, parents) = path.split_last()?;
    let mut table = document;
    for key in parents {
        table = table.get_mut(*key)?.as_table_mut()?;
    }
    match table.remove(*last)? {
        Value::Table(found) => Some(found),
        _ => None,
    }
}

/// ` (did you mean 'x'?)` for the choice most like `name`, as Python's
/// `difflib.get_close_matches(name, choices, n=1)` picks it, or nothing.
pub fn suggest(name: &str, choices: &[&str]) -> String {
    let name: Vec<char> = name.chars().collect();
    choices
        .iter()
        .map(|choice| (ratio(&name, &choice.chars().collect::<Vec<_>>()), *choice))
        .filter(|(score, _)| *score >= 0.6)
        .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)))
        .map(|(_, choice)| format!(" (did you mean '{choice}'?)"))
        .unwrap_or_default()
}

fn ratio(a: &[char], b: &[char]) -> f64 {
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    2.0 * matched(a, b) as f64 / total as f64
}

fn matched(a: &[char], b: &[char]) -> usize {
    let (mut best, mut start_a, mut start_b) = (0, 0, 0);
    for i in 0..a.len() {
        for j in 0..b.len() {
            let run = a[i..]
                .iter()
                .zip(&b[j..])
                .take_while(|(x, y)| x == y)
                .count();
            if run > best {
                (best, start_a, start_b) = (run, i, j);
            }
        }
    }
    if best == 0 {
        return 0;
    }
    best + matched(&a[..start_a], &b[..start_b])
        + matched(&a[start_a + best..], &b[start_b + best..])
}
