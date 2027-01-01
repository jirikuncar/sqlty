mod alter;
mod column_index;
mod columns;
mod index;
mod joins;
mod keys;
mod linked;
mod loader;
mod lookup;
mod losses;
mod names;
mod policies;
mod read;
mod readers;
mod resolve;
mod state;
#[cfg(test)]
mod test_support;
mod view_writes;

pub use column_index::{ColumnOf, NamedColumn};
pub(crate) use columns::is_key;
pub use joins::Join;
pub use keys::{Columns, NameRef, RelationKind, RelationRef};
pub(crate) use lookup::Lookup;
pub(crate) use names::{fold, folded, lowercase};
pub(crate) use read::{load_all, load_with};
#[cfg(test)]
pub(crate) use test_support::load;
pub(crate) use view_writes::{ViewKind, ViewWrites};

use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, OnceLock};

use sqlparser::ast::{CreatePolicyCommand, Expr};

use crate::analyzer::SqlDialect;
use crate::ddl::RowEvents;
use crate::{pattern, Pattern};

use crate::column::Column;
use linked::Linked;
use names::lookup_key;

pub(crate) type Typed = (Option<String>, Option<String>);

/// A column of a table or composite type.
#[derive(Clone, Debug)]
pub struct SchemaColumn {
    /// Lowercased name, for lookups and result column names.
    pub name: String,
    /// The name as SQL spells it, quotes kept, for `SELECT *` expansion. MySQL and SQLite
    /// keep the case of an unquoted name as declared, which their result columns show.
    pub ident: String,
    /// The canonical SQL type of the column.
    pub sql_type: String,
    /// The Python type when it is not the one `sql_type` maps to (an enum's `Literal`).
    pub python_type: Option<String>,
    /// Declared `NOT NULL`, `PRIMARY KEY` or an identity / `serial` column: a read of it
    /// is non-null unless an outer join makes it nullable.
    pub not_null: bool,
    /// Whether an INSERT that leaves the column out still gives it a value: a `DEFAULT`,
    /// `serial`, identity, generated or auto-increment column, or SQLite's rowid.
    pub has_default: bool,
    /// The `DEFAULT` an INSERT that leaves the column out writes.
    pub default: Option<Box<Expr>>,
    /// The expression a generated column is computed from, when it reads no other
    /// generated column.
    pub generated: Option<Box<Expr>>,
    /// Part of the table's primary key, which PostgreSQL lets a grouped query select
    /// the table's other columns by.
    pub primary_key: bool,
    pub(crate) foreign_key: bool,
    /// The labels of the enum the column has, `None` for other types.
    pub allowed_values: Option<Arc<[String]>>,
    pub(crate) values: Option<crate::values::ValueSet>,
    pub(crate) checked: Option<crate::values::ValueSet>,
    /// MySQL's `INVISIBLE`: read only by name, left out of `SELECT *` and of an `INSERT`
    /// without a column list.
    pub invisible: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct UserType {
    pub sql_type: String,
    pub python_type: Option<String>,
    /// An enum's labels.
    pub allowed_values: Option<Arc<[String]>>,
    /// The values of a `Literal` `python_type`, as data.
    pub values: Option<crate::values::ValueSet>,
    /// A domain that rejects NULL, which a composite field of it never holds.
    pub not_null: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum FunctionReturn {
    Scalar(Typed),
    SetOf(Typed),
    Rows(Vec<SchemaColumn>),
    Row(Typed, Vec<SchemaColumn>),
}

#[derive(Clone, Debug)]
pub(crate) struct Function {
    /// Arguments a call must give.
    pub required: usize,
    /// Arguments a call may give; `usize::MAX` for a `VARIADIC` function.
    pub max: usize,
    /// The types of the arguments before any `VARIADIC` one.
    pub args: Vec<Typed>,
    pub returns: FunctionReturn,
    /// `STRICT`: NULL exactly when an argument is. Any other function may return NULL.
    pub strict: bool,
    pub aggregate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aggregates {
    Never,
    Maybe,
    Always,
}

#[derive(Clone, Copy)]
pub(crate) struct Overloads<'a> {
    pub returns: Option<&'a FunctionReturn>,
    pub args: Option<&'a [Typed]>,
    pub strict: Option<bool>,
    pub aggregates: Aggregates,
}

impl<'a> Overloads<'a> {
    const NONE: Self = Overloads {
        returns: None,
        args: None,
        strict: None,
        aggregates: Aggregates::Never,
    };

    fn of(function: &'a Function) -> Self {
        Overloads {
            returns: Some(&function.returns),
            args: Some(&function.args),
            strict: Some(function.strict),
            aggregates: match function.aggregate {
                true => Aggregates::Always,
                false => Aggregates::Never,
            },
        }
    }

    fn or(self, function: &'a Function) -> Self {
        let other = Self::of(function);
        Overloads {
            returns: (self.returns).filter(|returns| same_return(returns, &function.returns)),
            args: self.args.filter(|_| self.args == other.args),
            strict: self.strict.map(|strict| strict && function.strict),
            aggregates: match self.aggregates == other.aggregates {
                true => self.aggregates,
                false => Aggregates::Maybe,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ForeignKey {
    pub columns: Vec<String>,
    pub table: String,
    pub referred: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IndexMethod {
    BTree,
    Hash,
    Trigram,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Index {
    pub columns: Vec<Option<String>>,
    pub reads: Vec<String>,
    pub method: IndexMethod,
    pub conflict_key: Option<ConflictKey>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ConflictKey {
    pub columns: Vec<String>,
    pub arbiter: Arbiter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Arbiter {
    Key,
    PartialKey,
    Missing,
}

impl Index {
    pub(crate) fn holds(&self, column: &str) -> bool {
        self.columns
            .iter()
            .flatten()
            .chain(&self.reads)
            .any(|name| name == column)
    }

    pub(crate) fn leads(&self, column: &str) -> bool {
        matches!(self.method, IndexMethod::BTree | IndexMethod::Hash)
            && self.columns.first().and_then(Option::as_deref) == Some(column)
    }

    pub(crate) fn finds(&self, column: &str) -> bool {
        match self.method {
            IndexMethod::BTree | IndexMethod::Hash => self.leads(column),
            IndexMethod::Trigram => self.columns.iter().flatten().any(|name| name == column),
            IndexMethod::Other => false,
        }
    }
}

#[derive(Clone, Debug)]
struct TableRelation {
    columns: Vec<SchemaColumn>,
    nonnull_groups: Vec<Vec<String>>,
    checks: Vec<Expr>,
    row_triggers: RowEvents,
    foreign_keys: Vec<ForeignKey>,
    declared_foreign_keys: Vec<ForeignKey>,
    unique: Vec<Vec<String>>,
    unread_keys: bool,
    indexes: Vec<Index>,
    row_security: bool,
    force_row_security: bool,
    row_security_at: Range<usize>,
    policies: Vec<Policy>,
    by_name: Vec<(u32, u32)>,
}

fn name_hash(name: &str) -> u32 {
    let mut hasher = rustc_hash::FxHasher::default();
    std::hash::Hash::hash(name, &mut hasher);
    std::hash::Hasher::finish(&hasher) as u32
}

impl TableRelation {
    fn indexed(mut self) -> Self {
        let mut by_name: Vec<(u32, u32)> = (0..self.columns.len() as u32)
            .map(|at| (name_hash(&self.columns[at as usize].name), at))
            .collect();
        by_name.sort_unstable();
        self.by_name = by_name;
        self
    }

    fn column(&self, name: &str) -> Option<&SchemaColumn> {
        self.position(name).map(|at| &self.columns[at])
    }

    fn position(&self, name: &str) -> Option<usize> {
        let hash = name_hash(name);
        let at = self.by_name.partition_point(|&(h, _)| h < hash);
        self.by_name[at..]
            .iter()
            .take_while(|&&(h, _)| h == hash)
            .map(|&(_, at)| at as usize)
            .find(|&at| self.columns[at].name == name)
    }
}

#[derive(Clone, Debug)]
enum Relation {
    Table(Arc<TableRelation>),
    View(Vec<Column>),
    Unknown,
}

/// The resolved schema the analyzer reads, built by
/// [`load_schema_with_skipped`](crate::analyzer::load_schema_with_skipped); cloning it is
/// cheap. Each named database shares the data of a schema it loads with another.
#[derive(Clone, Default)]
pub struct Catalog {
    data: Arc<CatalogData>,
    pub(crate) databases: Option<Arc<Databases>>,
    oldest: u32,
}

impl Catalog {
    pub(crate) fn routed(&self, mut databases: Databases) -> Self {
        let versions = &databases.versions;
        let oldest_of = |database: &str| {
            (versions.iter())
                .find(|(name, _)| name == database)
                .map_or(0, |(_, versions)| versions.oldest_release())
        };
        for (name, dialect, schema) in &mut databases.others {
            let absent = || {
                Arc::new(Databases {
                    name: name.clone(),
                    absent: true,
                    ..Databases::default()
                })
            };
            let base = schema
                .as_deref()
                .unwrap_or_else(|| crate::analyzer::empty(SqlDialect::from_name(dialect)));
            *schema = Some(Arc::new(Self {
                data: Arc::clone(&base.data),
                databases: schema
                    .as_ref()
                    .map_or_else(|| Some(absent()), |schema| schema.databases.clone()),
                oldest: oldest_of(name),
            }));
        }
        let oldest = oldest_of(&databases.name);
        Self {
            data: Arc::clone(&self.data),
            databases: Some(Arc::new(databases)),
            oldest,
        }
    }

    /// Whether the database has no schema: this one is empty and stands for none.
    pub fn absent(&self) -> bool {
        self.databases
            .as_ref()
            .is_some_and(|databases| databases.absent)
    }

    pub(crate) fn server(&self) -> Server {
        Server {
            extensions: self.data.extensions,
            oldest: self.oldest,
        }
    }

    /// Whether `other` was loaded from the same schema, whatever databases it routes to: a
    /// pointer check, not a comparison of contents.
    pub fn shares_data(&self, other: &Catalog) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
    }

    /// The databases this schema routes queries to, when it was loaded with them.
    pub fn databases(&self) -> Option<&Databases> {
        self.databases.as_deref()
    }

    /// This schema, routing queries to `databases`; it shares the tables of `schema`.
    pub fn with_databases(schema: &Catalog, databases: Databases) -> Arc<Catalog> {
        Arc::new(schema.routed(databases))
    }
}

/// The databases of a project with several: a query whose first line says `sqlty: db=NAME`
/// is read with that database's dialect and schema.
#[derive(Default)]
pub struct Databases {
    /// The name of the database the schema is.
    pub name: String,
    /// Whether the database has no schema: its queries are read without one.
    pub absent: bool,
    /// The other databases: name, dialect, and schema unless it has none.
    pub others: Vec<(String, &'static str, Option<Arc<Catalog>>)>,
    /// The server versions of each database that sets them, by name.
    pub versions: Vec<(String, crate::analyzer::Versions)>,
}

impl std::ops::Deref for Catalog {
    type Target = CatalogData;

    fn deref(&self) -> &CatalogData {
        &self.data
    }
}

impl std::ops::DerefMut for Catalog {
    fn deref_mut(&mut self) -> &mut CatalogData {
        Arc::make_mut(&mut self.data)
    }
}

#[derive(Clone, Default)]
struct NameIndex {
    relations: Sorted,
    columns: ColumnNames,
    functions: Sorted,
    referenced_by: ReferencedBy,
}

#[derive(Clone, Default)]
struct Sorted {
    by_key: Vec<Arc<str>>,
    by_name: Vec<Arc<str>>,
}

#[derive(Clone, Default)]
struct ColumnNames {
    schema: Vec<(u32, u32)>,
    system: Vec<(u32, u32)>,
}

#[derive(Clone, Default)]
struct ReferencedBy(Vec<(Arc<str>, Arc<str>, usize)>);

#[derive(Clone, Debug, PartialEq)]
struct Policy {
    name: String,
    restrictive: bool,
    command: Option<CreatePolicyCommand>,
    public: bool,
    using: Option<Expr>,
    with_check: Option<Expr>,
    at: Range<usize>,
}

#[cfg(test)]
thread_local! {
    static VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn visit() {
    VISITED.with(|count| count.set(count.get() + 1));
}

#[cfg(test)]
pub(crate) fn visited(run: impl FnOnce()) -> usize {
    VISITED.with(|count| count.set(0));
    run();
    VISITED.with(std::cell::Cell::get)
}

/// What a [`Catalog`] reads, shared between the databases that load one schema.
#[derive(Clone, Default)]
pub struct CatalogData {
    relations: FxHashMap<Arc<str>, Relation>,
    types: FxHashMap<String, UserType>,
    composites: FxHashMap<String, Vec<SchemaColumn>>,
    functions: FxHashMap<Arc<str>, Vec<Function>>,
    unknown_functions: FxHashMap<Arc<str>, ()>,
    type_names: FxHashMap<Arc<str>, ()>,
    search_path: Vec<String>,
    extensions: Extensions,
    extension_schemas: Vec<String>,
    user_relations: usize,
    postgres: bool,
    overrides: Arc<TypeOverrides>,
    index: NameIndex,
    tenants: OnceLock<FxHashMap<Arc<str>, Vec<Vec<String>>>>,
    sources: FxHashMap<Arc<str>, Source>,
    view_writes: FxHashMap<String, ViewWrites>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Source {
    pub(crate) at: Range<u32>,
    columns: Box<[Range<u32>]>,
    comments: Option<Box<Comments>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Comments {
    pub(super) relation: Option<Box<str>>,
    pub(super) columns: Box<[(u32, Box<str>)]>,
}

impl Source {
    pub(super) fn new(at: Range<u32>, columns: Box<[Range<u32>]>, comments: Comments) -> Self {
        let described = comments.relation.is_some() || !comments.columns.is_empty();
        Self {
            at,
            columns,
            comments: described.then(|| Box::new(comments)),
        }
    }

    pub(crate) fn column_at(&self, position: usize) -> Range<u32> {
        self.columns.get(position).unwrap_or(&self.at).clone()
    }

    pub(crate) fn comment(&self) -> Option<&str> {
        self.comments.as_ref()?.relation.as_deref()
    }

    pub(crate) fn column_comment(&self, position: usize) -> Option<&str> {
        let columns = &self.comments.as_ref()?.columns;
        let position = u32::try_from(position).ok()?;
        let found = columns
            .binary_search_by_key(&position, |(at, _)| *at)
            .ok()?;
        Some(&columns[found].1)
    }
}

/// Python types a project sets for SQL types or columns (`[tool.sqlty.types]`), for
/// values a converter above the driver changes: `DATE = "datetime.date"` when sqlite3
/// parses declared types, `"events.duration" = "datetime.timedelta"` for a duration
/// stored as an integer.
#[derive(Clone, Debug, Default)]
pub struct TypeOverrides {
    types: FxHashMap<String, String>,
    columns: BTreeMap<String, Entry>,
    linked: Linked,
    deprecated: FxHashMap<String, Deprecation>,
    tenancy: Option<Tenancy>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    order: usize,
    python: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Tenancy {
    table: String,
    exclude: Vec<String>,
    columns: Vec<String>,
    session_functions: Vec<String>,
}

const TENANCY: &str = "&tenancy";

/// The `types` pair [`TypeOverrides::new`] reads as `[tool.sqlty.tenancy]`: the tenant
/// table (`""` for none), the `table.column` tenant keys it excludes and adds, and the
/// functions a row-level security policy reads the session's tenant from.
///
/// ```
/// use sqlty_sql::analyzer::tenancy_type;
///
/// let pair = tenancy_type("orgs", &["audit_log.org_id"], &["events.org"], &["auth.uid"]);
/// assert_eq!(pair, ("&tenancy".to_string(), "orgs\taudit_log.org_id\tevents.org\tauth.uid".to_string()));
/// ```
pub fn tenancy_type(
    table: &str,
    exclude: &[&str],
    columns: &[&str],
    session_functions: &[&str],
) -> (String, String) {
    let value = format!(
        "{table}\t{}\t{}\t{}",
        exclude.join(","),
        columns.join(","),
        session_functions.join(",")
    );
    (TENANCY.to_string(), value)
}

fn column_key(key: &str) -> String {
    let (table, column) = key.rsplit_once('.').unwrap_or(("", key));
    format!("{}.{}", short_name(table), column.to_lowercase())
}

fn short_name(table: &str) -> String {
    table.rsplit('.').next().unwrap_or(table).to_lowercase()
}

/// A column scheduled for removal: what replaces it and when it goes, as configured.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deprecation {
    /// The column to read instead.
    pub replacement: Option<String>,
    /// The date after which it is removed.
    pub remove_after: Option<String>,
}

const DEPRECATED: &str = "!";

/// The `types` pair [`TypeOverrides::new`] reads as the deprecation of `table.column`: the
/// column to use instead and the date it is removed after, as
/// `[tool.sqlty.deprecated-columns]` gives them.
///
/// ```
/// use sqlty_sql::analyzer::deprecated_type;
///
/// let pair = deprecated_type("users.legacy_email", Some("email"), None);
/// assert_eq!(pair, ("!users.legacy_email".to_string(), "email\t".to_string()));
/// ```
pub fn deprecated_type(
    column: &str,
    replacement: Option<&str>,
    remove_after: Option<&str>,
) -> (String, String) {
    let value = format!(
        "{}\t{}",
        replacement.unwrap_or_default(),
        remove_after.unwrap_or_default()
    );
    (format!("{DEPRECATED}{column}"), value)
}

static DOTTED: Pattern = pattern!(r"[A-Za-z_]\w*(?:\.[A-Za-z_]\w*)+");

impl TypeOverrides {
    /// Overrides from `(key, python type)` pairs: a key with a dot is `table.column`, any
    /// other a SQL type name, read in `dialect` (`NUMERIC` sets `DECIMAL`). The first of two
    /// pairs for one column or type wins. An error names a key that is no type.
    pub fn new(entries: &[(String, String)], dialect: &str) -> Result<Self, String> {
        let dialect = SqlDialect::from_name(dialect);
        let mut overrides = TypeOverrides::default();
        for (order, (key, python)) in entries.iter().enumerate() {
            if key == TENANCY {
                let mut parts = python.split('\t');
                let table = parts.next().unwrap_or_default().to_lowercase();
                let mut list = || {
                    let part = parts.next().unwrap_or_default();
                    part.split(',')
                        .filter(|key| !key.is_empty())
                        .map(column_key)
                        .collect()
                };
                let (exclude, columns) = (list(), list());
                let functions = parts.next().unwrap_or_default().to_lowercase();
                overrides.tenancy = Some(Tenancy {
                    table,
                    exclude,
                    columns,
                    session_functions: functions
                        .split(',')
                        .filter(|name| !name.is_empty())
                        .map(String::from)
                        .collect(),
                });
                continue;
            }
            if let Some((table, column)) = key
                .strip_prefix(DEPRECATED)
                .and_then(|key| key.rsplit_once('.'))
            {
                let table = table.rsplit('.').next().unwrap_or(table);
                let key = format!("{}.{}", table.to_lowercase(), column.to_lowercase());
                let (replacement, remove_after) = python.split_once('\t').unwrap_or((python, ""));
                let given = |part: &str| (!part.is_empty()).then(|| part.to_string());
                let deprecation = Deprecation {
                    replacement: given(replacement),
                    remove_after: given(remove_after),
                };
                overrides.deprecated.insert(key, deprecation);
                continue;
            }
            if let Some((table, column)) = key.rsplit_once('.') {
                let table = table.rsplit('.').next().unwrap_or(table);
                let key = format!("{}.{}", table.to_lowercase(), column.to_lowercase());
                let python = python.clone();
                overrides
                    .columns
                    .entry(key)
                    .or_insert(Entry { order, python });
                continue;
            }
            let parsed = sqlparser::parser::Parser::new(dialect.parser_dialect().as_ref())
                .try_with_sql(&crate::analyzer::iso_types(key, dialect))
                .and_then(|mut parser| {
                    let parsed = parser.parse_data_type()?;
                    parser.expect_token(&sqlparser::tokenizer::Token::EOF)?;
                    Ok(parsed)
                })
                .map_err(|_| format!("`{key}` is not a SQL type"))?;
            let canonical = crate::analyzer::canonical_type(&parsed, dialect);
            overrides
                .types
                .entry(base_name(&canonical).to_string())
                .or_insert_with(|| python.clone());
        }
        Ok(overrides)
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
            && self.columns.is_empty()
            && self.deprecated.is_empty()
            && self.tenancy.is_none()
    }

    fn types_nothing(&self) -> bool {
        self.types.is_empty() && self.columns.is_empty() && self.linked.is_empty()
    }

    /// The dotted names in the Python types of the `table.column` entries.
    pub fn column_types(&self) -> impl Iterator<Item = &str> {
        let types = self.columns.values();
        types.flat_map(|entry| DOTTED.find_iter(&entry.python).map(|name| name.as_str()))
    }

    fn modules(&self) -> Vec<String> {
        let mut modules: Vec<String> = self
            .types
            .values()
            .chain(self.columns.values().map(|entry| &entry.python))
            .flat_map(|python| DOTTED.find_iter(python))
            .filter_map(|name| {
                name.as_str()
                    .rsplit_once('.')
                    .map(|(module, _)| module.to_string())
            })
            .collect();
        modules.sort();
        modules.dedup();
        modules
    }

    /// The type a SQL type name, such as `NUMERIC(10, 2)`, is overridden with.
    pub fn for_type(&self, sql_type: &str) -> Option<&str> {
        self.types.get(base_name(sql_type)).map(String::as_str)
    }

    /// The entry a column of `sql_type`, typed `python`, takes its type from: the one for its
    /// SQL type, or a `table.column` one naming a type sqlty does not infer.
    pub fn configured<'a>(
        &'a self,
        sql_type: Option<&str>,
        python: Option<&'a str>,
    ) -> Option<&'a str> {
        sql_type
            .and_then(|sql_type| self.for_type(sql_type))
            .filter(|value| python == Some(value))
            .or_else(|| {
                static INFERRED: LazyLock<std::collections::BTreeSet<&str>> =
                    LazyLock::new(crate::analyzer::python_types);
                python.filter(|python| {
                    self.columns.values().any(|entry| entry.python == *python)
                        && !INFERRED.contains(python)
                })
            })
    }

    fn deprecation(&self, relation: &str, column: &str) -> Option<&Deprecation> {
        if self.deprecated.is_empty() {
            return None;
        }
        let table = relation.rsplit('.').next().unwrap_or(relation);
        self.deprecated.get(&format!("{table}.{column}"))
    }

    fn names_columns(&self) -> bool {
        !self.columns.is_empty()
    }

    fn for_column(&self, relation: &str, column: &str) -> Option<&str> {
        match self.own_entry(relation, column) {
            Some(entry) => Some(&entry.python),
            None => self.linked.get(relation)?.get(column).map(String::as_str),
        }
    }

    fn own_entry(&self, relation: &str, column: &str) -> Option<&Entry> {
        let table = relation.rsplit('.').next().unwrap_or(relation);
        self.columns.get(&format!("{table}.{column}"))
    }
}

fn by_name<V>(map: &FxHashMap<String, V>) -> Vec<(&str, &V)> {
    let mut entries: Vec<(&str, &V)> = map
        .iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect();
    entries.sort_unstable_by_key(|(key, _)| *key);
    entries
}

fn base_name(sql_type: &str) -> &str {
    sql_type.split(['(', '<']).next().unwrap_or_default().trim()
}

const BUILTIN_SCHEMAS: [&str; 2] = ["pg_catalog", "information_schema"];

fn is_builtin(key: &str) -> bool {
    key.split_once('.')
        .is_some_and(|(schema, _)| BUILTIN_SCHEMAS.contains(&schema))
}

impl Catalog {
    fn norm<'a>(&self, name: &'a str) -> &'a str {
        if self.postgres {
            name
        } else {
            name.rsplit('.').next().unwrap_or(name)
        }
    }

    fn find(&self, name: &str) -> Option<&Relation> {
        #[cfg(test)]
        visit();
        lookup_key(&self.relations, &self.search_path, self.norm(name))
            .and_then(|key| self.relations.get(key))
    }

    pub(crate) fn source(&self, name: &str) -> Option<(&str, &Source)> {
        let key = lookup_key(&self.relations, &self.search_path, self.norm(name))?;
        let (key, source) = self.sources.get_key_value(key)?;
        Some((key, source))
    }

    pub(crate) fn column_position(&self, key: &str, column: &str) -> Option<usize> {
        match self.relations.get(key)? {
            Relation::Table(table) => table.position(column),
            Relation::View(columns) => columns.iter().position(|c| c.name == column),
            Relation::Unknown => None,
        }
    }

    pub(crate) fn view_writes(&self, name: &str) -> Option<&ViewWrites> {
        let key = lookup_key(&self.relations, &self.search_path, self.norm(name))?;
        matches!(self.relations.get(key)?, Relation::View(_))
            .then(|| self.view_writes.get(key))
            .flatten()
    }

    pub(crate) fn row_triggers(&self, name: &str) -> RowEvents {
        match self.find(name) {
            Some(Relation::Table(table)) => table.row_triggers,
            _ => RowEvents::default(),
        }
    }

    pub(crate) fn table_id(&self, name: &str) -> Option<&str> {
        self.table_entry(name).map(|(key, _)| key)
    }

    fn table_entry(&self, name: &str) -> Option<(&str, &TableRelation)> {
        let key = lookup_key(&self.relations, &self.search_path, self.norm(name))?;
        Some((key, self.table_at(key)?))
    }

    fn table_at(&self, key: &str) -> Option<&TableRelation> {
        match self.relations.get(key)? {
            Relation::Table(table) => Some(table),
            _ => None,
        }
    }

    pub(crate) fn foreign_keys(&self, name: &str) -> impl Iterator<Item = &ForeignKey> {
        let keys = self
            .table_entry(name)
            .map_or(&[][..], |(_, table)| &table.foreign_keys);
        keys.iter().filter(|fk| {
            matches!(self.relations.get(fk.table.as_str()), Some(Relation::Table(target)) if !target.row_security)
        })
    }

    pub(crate) fn declared_foreign_keys(&self, name: &str) -> Option<(&str, Vec<&ForeignKey>)> {
        let (key, table) = self.table_entry(name)?;
        let current = |fk: &&ForeignKey| {
            matches!(self.relations.get(fk.table.as_str()), Some(Relation::Table(target))
                if fk.referred.iter().all(|name| target.columns.iter().any(|c| c.name == *name)))
        };
        Some((
            key,
            table.declared_foreign_keys.iter().filter(current).collect(),
        ))
    }

    pub(crate) fn unique_keys(&self, name: &str) -> Option<Vec<Vec<&str>>> {
        let Some(Relation::Table(table)) = self.find(name) else {
            return None;
        };
        let primary: Vec<&str> = table
            .columns
            .iter()
            .filter(|column| column.primary_key)
            .map(|column| column.name.as_str())
            .collect();
        let unique = table
            .unique
            .iter()
            .map(|key| key.iter().map(String::as_str).collect());
        Some(
            (!primary.is_empty())
                .then_some(primary)
                .into_iter()
                .chain(unique)
                .collect(),
        )
    }

    pub(crate) fn conflict_arbiter(&self, name: &str, target: &[String]) -> Option<Arbiter> {
        let (_, table) = self.table_entry(name).filter(|(_, t)| !t.unread_keys)?;
        let covers = |key: &[&str]| {
            key.iter().all(|column| target.iter().any(|t| t == column))
                && target.iter().all(|column| key.contains(&column.as_str()))
        };
        if self.unique_keys(name)?.iter().any(|key| covers(key)) {
            return Some(Arbiter::Key);
        }
        let keys = table.indexes.iter().flat_map(|index| &index.conflict_key);
        let covering = keys.filter(|key| {
            let columns: Vec<&str> = key.columns.iter().map(String::as_str).collect();
            covers(&columns)
        });
        Some(
            covering
                .map(|key| key.arbiter)
                .min()
                .unwrap_or(Arbiter::Missing),
        )
    }

    pub(crate) fn indexes(&self, name: &str) -> &[Index] {
        self.table_entry(name)
            .map_or(&[], |(_, table)| &table.indexes)
    }

    pub(crate) fn entity<'c>(&'c self, name: &str, column: &'c str) -> Option<(&'c str, &'c str)> {
        let mut table = self.table_id(name)?;
        let mut column = column;
        for _ in 0..32 {
            let next = self.table_at(table)?.foreign_keys.iter().find_map(|fk| {
                let at = fk.columns.iter().position(|c| *c == column)?;
                let (parent, _) = self.relations.get_key_value(fk.table.as_str())?;
                Some((&**parent, fk.referred.get(at)?.as_str()))
            });
            match next {
                Some(found) if found != (table, column) => (table, column) = found,
                _ => {
                    let keys = self.unique_keys(table)?;
                    let keyed = keys.iter().flatten().any(|c| *c == column);
                    return keyed.then_some((table, column));
                }
            }
        }
        None
    }

    pub(crate) fn is_unmodelled_system_relation(&self, name: &str) -> bool {
        self.postgres
            && self.find(name).is_none()
            && (is_builtin(name) || !name.contains('.') && name.starts_with("pg_"))
    }

    pub(crate) fn user_type(&self, name: &str) -> Option<&UserType> {
        lookup_key(&self.types, &self.search_path, self.norm(name))
            .and_then(|key| self.types.get(key))
    }

    pub(crate) fn composite(&self, name: &str) -> Option<&[SchemaColumn]> {
        lookup_key(&self.composites, &self.search_path, self.norm(name))
            .and_then(|key| self.composites.get(key))
            .map(Vec::as_slice)
    }

    fn overloads(&self, name: &str, args: usize) -> Overloads<'_> {
        let key = lookup_key(&self.functions, &self.search_path, self.norm(name));
        let overloads = key.and_then(|key| self.functions.get(key));
        let mut fits =
            (overloads.into_iter().flatten()).filter(|f| f.required <= args && args <= f.max);
        fits.next().map_or(Overloads::NONE, |first| {
            fits.fold(Overloads::of(first), Overloads::or)
        })
    }

    pub(crate) fn returns_rows(&self, key: &str) -> bool {
        self.functions.get(key).is_some_and(|overloads| {
            overloads
                .iter()
                .any(|f| !matches!(f.returns, FunctionReturn::Scalar(_)))
        })
    }

    pub(crate) fn defines_function(&self, name: &str) -> bool {
        let name = self.norm(name);
        lookup_key(&self.functions, &self.search_path, name).is_some()
            || lookup_key(&self.unknown_functions, &self.search_path, name).is_some()
    }

    pub(crate) fn has_extension_schema(&self, schema: &str) -> bool {
        self.extension_schemas.iter().any(|within| within == schema)
    }

    pub(crate) fn defines_type(&self, name: &str) -> bool {
        lookup_key(&self.type_names, &self.search_path, self.norm(name)).is_some()
    }

    /// The modules the project's `[tool.sqlty.types]` name, beyond the standard ones a row
    /// type may need.
    pub fn type_modules(&self) -> Vec<String> {
        self.overrides.modules()
    }

    /// The `[tool.sqlty.types]` the schema was loaded with.
    pub fn type_overrides(&self) -> &Arc<TypeOverrides> {
        &self.overrides
    }

    /// Whether `[tool.sqlty.types]` has a `table.column` entry.
    pub fn types_columns(&self) -> bool {
        self.overrides.names_columns()
    }

    pub(crate) fn deprecation(&self, relation: &str, column: &str) -> Option<&Deprecation> {
        self.overrides.deprecation(relation, column)
    }

    /// Whether the schema defines no table or view of its own.
    pub fn is_empty(&self) -> bool {
        self.user_relations == 0
    }
}

fn same_return(a: &FunctionReturn, b: &FunctionReturn) -> bool {
    match (a, b) {
        (FunctionReturn::Scalar(a), FunctionReturn::Scalar(b))
        | (FunctionReturn::SetOf(a), FunctionReturn::SetOf(b))
        | (FunctionReturn::Row(a, _), FunctionReturn::Row(b, _)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;

    impl Catalog {
        fn table(&self, name: &str) -> Option<&[SchemaColumn]> {
            Lookup::new(self).table(name)
        }

        fn view(&self, name: &str) -> Option<&[Column]> {
            Lookup::new(self).view(name)
        }
    }

    fn pg(sql: &str) -> Catalog {
        load(sql, "postgres").0
    }

    #[test]
    fn statements_on_one_table_do_not_copy_it() {
        let head = "CREATE TABLE t (id int PRIMARY KEY, a int, b int);
            CREATE VIEW v AS SELECT id FROM t;\n";
        let each = |n: usize, statement: &dyn Fn(usize) -> String| -> String {
            (0..n).map(statement).collect()
        };
        let trigger =
            |i| format!("CREATE TRIGGER g{i} BEFORE INSERT ON t FOR EACH ROW SET NEW.a = 1;\n");
        let cases: [(&str, &dyn Fn(usize) -> String); 9] = [
            ("postgres", &|n| {
                each(n, &|i| format!("CREATE UNIQUE INDEX i{i} ON t (a, b);\n"))
            }),
            ("postgres", &|n| {
                each(n, &|i| format!("ALTER TABLE t ADD COLUMN c{i} int;\n"))
            }),
            ("postgres", &|n| {
                each(n, &|i| {
                    format!("ALTER TABLE t ADD CONSTRAINT u{i} UNIQUE (a, b);\n")
                })
            }),
            ("postgres", &|n| {
                each(n, &|i| {
                    format!(
                        "ALTER TABLE t ADD CONSTRAINT f{i} FOREIGN KEY (a) REFERENCES t (id);\n"
                    )
                })
            }),
            ("postgres", &|n| {
                each(n, &|i| {
                    format!("ALTER TABLE t ADD CONSTRAINT k{i} CHECK (a IS NOT NULL OR b IS NOT NULL);\n")
                })
            }),
            ("postgres", &|n| {
                each(n, &|i| {
                    format!(
                        "ALTER TABLE t ADD COLUMN c{i} int;
                        ALTER TABLE t ADD CONSTRAINT k{i} CHECK (t.c{i} IN (1, 2));
                        ALTER TABLE t ADD CONSTRAINT n{i} CHECK (c{i} > 0);\n"
                    )
                })
            }),
            ("postgres", &|n| {
                each(n, &trigger) + &each(n, &|i| format!("DROP TRIGGER g{i} ON t;\n"))
            }),
            ("mysql", &|n| {
                each(n, &|i| {
                    format!("ALTER TABLE t ADD COLUMN c{i} int AFTER id;\n")
                })
            }),
            ("mysql", &|n| {
                each(n, &trigger) + &each(n, &|i| format!("DROP TRIGGER g{i};\n"))
            }),
        ];
        for (dialect, statements) in cases {
            let allocations = |n| {
                let sql = format!("{head}{}", statements(n));
                crate::analyzer::allocations(|| drop(load(&sql, dialect)))
            };
            allocations(0);
            let (base, small, large) = (allocations(0), allocations(100), allocations(400));
            assert!(
                (large - base) < 5 * (small - base),
                "{dialect} {:?}: {} then {} allocations",
                statements(1),
                small - base,
                large - base
            );
        }
    }

    fn synthetic(tables: usize, every_ten: &str, head: &str) -> String {
        let mut sql = String::from(
            "CREATE TYPE mood AS ENUM ('a', 'b', 'c');\nCREATE DOMAIN pct AS integer CHECK (VALUE >= 0);\n",
        );
        sql.push_str(head);
        for t in 0..tables {
            sql.push_str(&format!("CREATE TABLE t{t} (\n  id serial PRIMARY KEY,\n"));
            sql.push_str("  name text NOT NULL,\n  mood mood,\n  share pct,\n  born date,\n");
            sql.push_str("  seen timestamptz,\n  score numeric(10, 2),\n  tags text[],\n");
            sql.push_str("  meta jsonb,\n  active boolean NOT NULL DEFAULT true,\n");
            sql.push_str("  ref_id integer,\n  note varchar(40)\n);\n");
            if t % 3 == 0 {
                sql.push_str(&format!(
                    "CREATE VIEW v{t} AS SELECT id, name, mood, share FROM t{t};\n"
                ));
            }
            if t % 10 == 9 {
                sql.push_str(&every_ten.replace("{n}", &t.to_string()));
            }
        }
        sql
    }

    #[test]
    #[ignore = "timing, run by hand in release mode"]
    fn perf_synthetic_schema_load() {
        let function =
            "CREATE FUNCTION f{n}(a integer) RETURNS integer LANGUAGE sql AS 'SELECT 1';\n";
        let cases = [
            ("no functions", synthetic(270, "", "")),
            ("function every 10 tables", synthetic(270, function, "")),
            (
                "plus one SETOF function",
                synthetic(
                    270,
                    function,
                    "CREATE FUNCTION rows() RETURNS SETOF integer LANGUAGE sql AS 'SELECT 1';\n",
                ),
            ),
        ];
        for (name, sql) in &cases {
            let mut best = std::time::Duration::MAX;
            let mut builds = 0;
            for _ in 0..15 {
                resolve::BUILDS.with(|count| count.set(0));
                let start = std::time::Instant::now();
                let catalog = pg(sql);
                best = best.min(start.elapsed());
                builds = resolve::BUILDS.with(std::cell::Cell::get);
                assert!(catalog.table("t0").is_some());
            }
            println!("perf {name:28} best of 15: {best:>10.2?}  build() calls: {builds}");
        }
    }

    fn view_cols(catalog: &Catalog, view: &str) -> Vec<String> {
        catalog
            .view(view)
            .unwrap_or_else(|| panic!("no view {view}"))
            .iter()
            .map(|c| format!("{}:{}", c.name, c.sql_type.as_deref().unwrap_or("?")))
            .collect()
    }

    #[test]
    fn test_functions_between_views_resolve_once() {
        let mut sql = String::new();
        for i in 0..200 {
            sql += &format!("CREATE TABLE t{i} (id int);\n");
            sql +=
                &format!("CREATE FUNCTION f{i}() RETURNS SETOF t{i} LANGUAGE sql AS 'select 1';\n");
            sql += &format!("CREATE VIEW v{i} AS SELECT * FROM f{i}();\n");
        }
        let _ = pg("");
        resolve::FUNCTIONS_RESOLVED.with(|count| count.set(0));
        let _ = pg("");
        let builtin = resolve::FUNCTIONS_RESOLVED.with(|count| count.replace(0));
        let c = pg(&sql);
        assert_eq!(view_cols(&c, "v199"), ["id:INT"]);
        assert_eq!(
            resolve::FUNCTIONS_RESOLVED.with(std::cell::Cell::get),
            2 * (200 + builtin)
        );
    }

    #[test]
    fn test_type_index_and_path_changes_do_not_rebuild_the_catalog() {
        let _ = pg("");
        let builds = |step: &str, n: usize| {
            let steps: String = (0..n)
                .map(|i| {
                    step.replace('#', &i.to_string())
                        + &format!("CREATE VIEW v{i} AS SELECT id FROM t;")
                })
                .collect();
            resolve::BUILDS.with(|count| count.set(0));
            let _ = pg(&format!(
                "CREATE TYPE mood AS ENUM ('a'); CREATE TABLE t (id int, m mood); CREATE VIEW v AS SELECT id FROM t; {steps} SET search_path TO public;"
            ));
            resolve::BUILDS.with(std::cell::Cell::get)
        };
        for step in [
            "CREATE TYPE pair# AS (l int, r text);",
            "CREATE DOMAIN d# AS text; DROP DOMAIN d#;",
            "ALTER TYPE mood ADD VALUE 'v#';",
            "CREATE SCHEMA s#; SET search_path TO s#, public;",
            "CREATE INDEX i# ON t (id); DROP INDEX i#;",
            "CREATE TABLE a# (id int); ALTER TABLE a# RENAME TO b#;",
            "DROP SEQUENCE IF EXISTS q#;",
            "DROP EXTENSION IF EXISTS q#;",
        ] {
            assert_eq!(builds(step, 2), builds(step, 16), "{step}");
        }
    }

    #[test]
    fn test_a_view_sees_the_types_of_its_place_in_the_script() {
        let script = |steps: &[(&str, &str)]| {
            let mut sql = String::from(
                "CREATE SCHEMA s; CREATE TABLE t (a dom); CREATE VIEW first AS SELECT a FROM t;",
            );
            sql += "CREATE FUNCTION f() RETURNS dom LANGUAGE sql AS 'select 1';";
            sql += "CREATE FUNCTION g(x dom) RETURNS TABLE (b dom) LANGUAGE sql AS 'select 1';";
            for (i, (step, _)) in steps.iter().enumerate() {
                sql += &format!("{step}; CREATE VIEW public.v{i} AS SELECT a, f() AS f FROM t;");
                sql += &format!("CREATE VIEW public.w{i} AS SELECT b FROM g(NULL);");
            }
            let c = pg(&sql);
            for (i, (step, expected)) in steps.iter().enumerate() {
                let found = view_cols(&c, &format!("v{i}"));
                let columns = [format!("a:{expected}"), format!("f:{expected}")];
                assert_eq!(found, columns, "{step}");
                let found = view_cols(&c, &format!("w{i}"));
                assert_eq!(found, [format!("b:{expected}")], "{step}");
            }
        };
        script(&[
            ("SELECT 1", "DOM"),
            ("CREATE DOMAIN dom AS int", "INT"),
            ("DROP DOMAIN dom", "DOM"),
            ("CREATE DOMAIN s.dom AS text", "DOM"),
            ("SET search_path TO s, public", "TEXT"),
            ("CREATE DOMAIN public.dom AS int", "TEXT"),
            ("SET search_path TO public", "INT"),
            ("SET search_path TO pg_catalog, s, public", "TEXT"),
        ]);
        script(&[
            ("CREATE DOMAIN base AS int", "DOM"),
            ("CREATE DOMAIN dom AS base", "INT"),
            ("DROP DOMAIN base", "BASE"),
            ("CREATE TYPE base AS (l int)", "BASE"),
            ("ALTER TYPE base RENAME TO other", "BASE"),
            ("CREATE DOMAIN base AS text", "TEXT"),
            ("DROP DOMAIN dom", "DOM"),
            ("CREATE DOMAIN dom AS base", "TEXT"),
        ]);
    }

    #[test]
    fn test_a_view_sees_the_functions_of_its_place_in_the_script() {
        let c = pg("CREATE SCHEMA s;
            CREATE TABLE item (a int);
            CREATE TABLE s.item (b text);
            CREATE FUNCTION f() RETURNS SETOF item LANGUAGE sql AS 'select 1';
            CREATE FUNCTION g(x int) RETURNS int LANGUAGE sql AS 'select 1';
            CREATE FUNCTION g(x int, y int) RETURNS text LANGUAGE sql AS 'select 1';
            CREATE VIEW v0 AS SELECT * FROM public.f();
            SET search_path TO s, public;
            CREATE VIEW public.v1 AS SELECT * FROM public.f();
            DROP FUNCTION IF EXISTS public.g(text);
            CREATE VIEW public.v2 AS SELECT public.g(1) AS one, public.g(1, 2) AS two;
            DROP FUNCTION public.g(int);
            CREATE VIEW public.v4 AS SELECT two, public.g(1, 2) AS again FROM public.v2;
            CREATE FUNCTION public.h() RETURNS int LANGUAGE sql AS 'select 1';
            SET search_path TO pg_catalog, s, public;
            CREATE VIEW public.v5 AS SELECT public.h() AS h;");
        assert_eq!(view_cols(&c, "v5"), ["h:INT"]);
        assert_eq!(view_cols(&c, "v0"), ["a:INT"]);
        assert_eq!(view_cols(&c, "v1"), ["b:TEXT"]);
        assert_eq!(view_cols(&c, "v2"), ["one:INT", "two:TEXT"]);
        assert_eq!(view_cols(&c, "v4"), ["two:TEXT", "again:TEXT"]);
    }

    #[test]
    fn test_functions_and_noop_alters_do_not_rebuild_the_catalog() {
        let _ = pg("");
        resolve::BUILDS.with(|count| count.set(0));
        let _ = pg("CREATE TABLE t (id int);
            CREATE VIEW v1 AS SELECT id FROM t;
            CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'select 1';
            CREATE FUNCTION g() RETURNS SETOF t LANGUAGE sql AS 'select 1';
            ALTER TABLE t OWNER TO app;
            ALTER TABLE t ADD CONSTRAINT fk FOREIGN KEY (id) REFERENCES t (id);
            CREATE VIEW v2 AS SELECT id FROM t;
            DROP FUNCTION f();");
        assert_eq!(resolve::BUILDS.with(std::cell::Cell::get), 2);
        let builds = |n: usize| {
            let mut sql = String::from("CREATE SCHEMA app; SET search_path TO app, public;\n");
            for i in 0..n {
                sql += &format!("CREATE VIEW v{i} AS SELECT * FROM t{i};\n");
            }
            for i in 0..n {
                sql += &format!("CREATE TABLE t{i} (id int);\n");
            }
            resolve::BUILDS.with(|count| count.set(0));
            let _ = pg(&(sql + "SET search_path TO public;"));
            resolve::BUILDS.with(std::cell::Cell::get)
        };
        assert_eq!(builds(4), builds(64));
    }
}

/// `(kind, name)` of a schema table or view that could not be parsed, `("statement", text)`
/// of a statement that does not parse and would set keys, `NOT NULL`, defaults or a type, or
/// `("limit", name)` of what the schema's size limits leave unknown.
pub type SkippedObject = (&'static str, String);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Extensions(pub(crate) u32);

impl Extensions {
    pub(crate) fn admit(self, bit: u32) -> bool {
        bit == 0 || self.0 & bit != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Server {
    pub(crate) extensions: Extensions,
    pub(crate) oldest: u32,
}
