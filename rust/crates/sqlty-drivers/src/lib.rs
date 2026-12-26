//! What sqlty knows about the database drivers of each host language, compiled from one
//! definition per driver in `drivers/<language>/<driver>.driver.toml` (see `drivers/README.md`).

include!(concat!(env!("OUT_DIR"), "/drivers.rs"));

/// The language a driver is used from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// Python source.
    Python,
    /// Go source.
    Go,
    /// TypeScript and JavaScript source.
    TypeScript,
}

/// One driver's definition.
#[derive(Debug)]
pub struct Driver {
    /// `<language>.<name>`, as in its file.
    pub id: &'static str,
    /// The name users configure it by: the file name without `.driver.toml`.
    pub name: &'static str,
    /// What messages call it: its `title`, or its package.
    pub title: &'static str,
    /// The language its code is written in.
    pub language: Language,
    /// The package users import.
    pub package: &'static str,
    /// The dialects it connects to.
    pub dialects: &'static [&'static str],
    /// Whether it is the one whose values a dialect it serves gets when none is configured.
    pub default: bool,
    /// The placeholder style it binds per dialect, `default` for the rest; native when absent.
    pub placeholders: &'static [(&'static str, Placeholders)],
    /// What it does that a table cannot say, implemented once by the engine.
    pub behaviours: &'static [Behaviour],
    /// Methods of a receiver that return another receiver of it (`connection.cursor()`).
    pub via: &'static [&'static str],
    /// What its own calls return rows as, in messages (`tuples`).
    pub rows: Option<&'static str>,
    /// What runs a query into typed rows instead, in messages.
    pub typed_rows: Option<&'static str>,
    /// The module whose classes compose a query from parts (`psycopg.sql`), rendered as the
    /// driver renders them, with its template format specs (`:i`, `:l`, `:q`).
    pub composes: Option<&'static str>,
    /// The classes, constructors and objects that are its connections and cursors.
    pub receivers: &'static [Receiver],
    /// The calls that run a query.
    pub calls: &'static [Call],
    /// The host types it loads SQL types as, overriding the dialect's reference driver.
    pub values: &'static [Values],
    /// The host types it sends typed, so it refuses text for them.
    pub sends: &'static [Sends],
    /// How it reads a tagged template.
    pub templates: Templates,
    /// The SQL types the codecs a user declares a column with decode.
    pub codecs: &'static [Codecs],
}

/// How a TypeScript driver reads the tagged templates it runs.
#[derive(Debug)]
pub struct Templates {
    /// What a target without a `transform` wraps the row type in, `{type}` its place.
    pub transform: Option<&'static str>,
    /// The type names of interpolated SQL whose text is not known.
    pub fragments: &'static [&'static str],
    /// The methods of the tag's object that write a fragment, which cannot run alone.
    pub fragment_tags: &'static [&'static str],
    /// Methods of the tag's object that answer a count, whatever the statement returns.
    pub counts: &'static [&'static str],
    /// The objects whose calls and members are SQL whose text is not known when type
    /// information is missing; `{tag}` is the tag's own object.
    pub helpers: &'static [&'static str],
    /// The SQL each token type is sent as, `{}` the place of its placeholder.
    pub tokens: &'static [(&'static str, &'static str)],
    /// What to write in place of a value after `IN`, and after `NOT IN`, which PostgreSQL
    /// refuses.
    pub in_list: Option<[&'static str; 2]>,
    /// The type names of the values it takes, any other being SQL whose text is not known;
    /// any type but `fragments` when empty.
    pub interpolates: &'static [&'static str],
    /// The methods called on a template that make it an expression, not a statement.
    pub expressions: &'static [&'static str],
    /// The method called on a template with an object literal that declares its columns.
    pub declares: Option<&'static str>,
    /// The codec to declare a column of a SQL type name or kind with.
    pub codecs: &'static [(&'static str, &'static str)],
}

/// Codecs that decode the same SQL types, with one source.
#[derive(Debug)]
pub struct Codecs {
    /// The entry's id.
    pub id: &'static str,
    /// The codecs' own ids (`pg/int4@1`).
    pub names: &'static [&'static str],
    /// The SQL type names and kinds they decode.
    pub decodes: &'static [&'static str],
}

/// The placeholders a driver binds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholders {
    /// The dialect's own (`$1`, `?`, `:name`).
    Native,
    /// `%s` and `%(name)s` only.
    Percent,
    /// `%s` and `%(name)s`, which it rewrites to the dialect's own, and those too.
    PercentOrNative,
}

/// Something a driver or call does that the engine implements once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behaviour {
    /// It writes a `Date` parameter with its UTC offset (`+00:00`), not as `Z`.
    DatesWithOffset,
    /// Its parameters are checked only in the dialects it lists.
    DialectBound,
    /// A call of its tag with an array, after `IN`, is a list of one parameter per element.
    ListHelper,
    /// A lone value that is not a sequence or mapping binds to one `%s`.
    LoneValue,
    /// It cannot read an array of arrays.
    FlatArrays,
    /// It binds `:name` placeholders from the fields of a struct or the keys of a map, and
    /// reads `::` as an escaped `:`.
    NamedParams,
    /// It returns a statement that runs the query later.
    Prepares,
    /// It throws on a `Date` parameter.
    RefusesDates,
    /// It runs the query of the statement it is called on.
    RunsPrepared,
    /// It sends parameter values to PostgreSQL as text, which the engine checks against their
    /// SQL type.
    SendsText,
    /// It serializes a boolean parameter by its own rules, so any value is accepted.
    SerializesBooleans,
    /// It reads a number sent as a date as milliseconds, refusing what `Date` cannot hold.
    SerializesDates,
    /// A connection may set its own codec for JSON, so a `str` is a value it encodes.
    JsonCodecs,
    /// It sends a JSON parameter as `JSON.stringify` writes it, refusing a `bigint`.
    SerializesJson,
    /// `None` for parameters sends the query without formatting it.
    NoneIsNoParams,
    /// Its tag takes no row type, so only the SQL is checked.
    SqlOnly,
    /// A `str` or `bytes` passed as parameters is a sequence of them, not one value.
    TextIsSequence,
    /// An optional type form comes between the query and its parameters.
    TypeForm,
    /// It sends `undefined` as `NULL`; others refuse it.
    UndefinedIsNull,
    /// It returns an array whose element type it does not load as the array's text.
    UnknownArraysAsText,
    /// Parameters are sent untyped, so PostgreSQL infers their type from the query.
    UntypedParameters,
}

/// Connections and cursors of a driver.
#[derive(Debug)]
pub struct Receiver {
    /// The entry's id.
    pub id: &'static str,
    /// Qualified class names; calling one also makes a receiver.
    pub classes: &'static [&'static str],
    /// Qualified functions that return a receiver.
    pub constructors: &'static [&'static str],
    /// Qualified module-level receivers, or mappings of them.
    pub objects: &'static [&'static str],
}

/// What a call runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    /// A receiver of the driver.
    Receiver,
    /// Any name: the query wrapper identifies the driver.
    Any,
    /// The attribute of that name of any value (Django's `Model.objects`).
    Attribute(&'static str),
}

impl On {
    /// The attribute the methods are called on, for [`On::Attribute`].
    pub fn attribute(self) -> Option<&'static str> {
        match self {
            Self::Attribute(name) => Some(name),
            Self::Receiver | Self::Any => None,
        }
    }
}

/// How a call takes its parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Params {
    /// One sequence or mapping argument after the query.
    Argument,
    /// One mapping argument, or none; other calls are not this driver's.
    Mapping,
    /// One argument holding a sequence or mapping per execution.
    Rows,
    /// Each argument after the query is one parameter.
    Variadic,
    /// One argument holding a sequence of parameters per execution.
    VariadicRows,
}

/// A call that runs a query.
#[derive(Debug)]
pub struct Call {
    /// The entry's id.
    pub id: &'static str,
    /// Method names, called on what `on` says.
    pub methods: &'static [&'static str],
    /// Qualified function names.
    pub functions: &'static [&'static str],
    /// What the methods are called on.
    pub on: On,
    /// The position of the query argument.
    pub query: usize,
    /// How the parameters follow it.
    pub params: Params,
    /// The keywords the parameters may be passed by instead, first found wins.
    pub keywords: &'static [&'static str],
    /// Whether it returns rows the driver builds, so a `SQL[Row]` row type is not applied.
    pub rows: bool,
    /// Whether it builds each row as the query's row type.
    pub builds_rows: bool,
    /// The name it reads rows by, when the call itself reads them.
    pub reads: Option<&'static str>,
    /// Qualified functions the query must be wrapped in.
    pub wraps: &'static [&'static str],
    /// Whether rows read by a call chained on its result are checked.
    pub chained_reads: bool,
    /// What it does that a table cannot say.
    pub behaviours: &'static [Behaviour],
}

/// Host types keyed by a SQL type name, as the analyzer spells it, or by a kind of type that
/// groups the names a driver treats alike (`int32`, `text`, `timestamp`).
pub type Table = &'static [(&'static str, &'static [&'static str])];

/// A group of host types a driver loads SQL types as, with one source.
#[derive(Debug)]
pub struct Values {
    /// The entry's id.
    pub id: &'static str,
    /// The dialects it holds for, all of the driver's when empty.
    pub dialects: &'static [&'static str],
    /// The host types each SQL type loads as, the best first; one in Python and TypeScript.
    pub reads: Table,
    /// The host type of an array's elements, where it differs from `reads`.
    pub arrays: Table,
    /// Host types a parameter of a SQL type also binds from, besides `reads`.
    pub binds: Table,
    /// The host types of values MySQL computes, where they differ from `reads`.
    pub computed: Table,
    /// The host type of a value by the Python type of its storage class (`int`, `str`), for a
    /// driver that loads values by what is stored rather than by the declared type.
    pub classes: &'static [(&'static str, &'static str)],
    /// The host type of a value none of the tables names.
    pub otherwise: Option<&'static str>,
    /// The SQL types, `ARRAY<...>` included, it fails to read.
    pub unreadable: &'static [&'static str],
    /// Whether these are how the reference driver of its dialects loads values, which the
    /// dialect gets without a `driver` setting, rather than what a `driver` setting adds.
    pub baseline: bool,
}

/// Host types a driver sends typed, with one source.
#[derive(Debug)]
pub struct Sends {
    /// The entry's id.
    pub id: &'static str,
    /// Host types a parameter is encoded as, so a text value is refused for them.
    pub strict: &'static [&'static str],
    /// The SQL type a value of a host type is sent with, whatever the query says.
    pub types: &'static [(&'static str, &'static str)],
}

/// The definitions of the Go drivers as the analyzer reads them: JSON with a `drivers` list,
/// each with its `name`, `calls` (`id`, `packages`, `methods`, `functions`, `type`, `dest`,
/// `dest_names`, `behaviours`) and the qualified type patterns `options`, `rewriters`,
/// `namers`, `mappers`, `nullable` and `null_wrappers` (`pkg.Name`, `pkg.Prefix*`, `pkg.*`).
pub fn go_json() -> &'static str {
    GO_JSON
}

/// Every driver definition.
pub fn all() -> &'static [Driver] {
    DRIVERS
}

/// The driver of `language` named `name`, if it has a definition.
///
/// ```
/// use sqlty_drivers::{find, Language};
/// assert_eq!(find(Language::Python, "psycopg").map(|d| d.package), Some("psycopg"));
/// assert!(find(Language::Python, "psycopg2").is_none());
/// ```
pub fn find(language: Language, name: &str) -> Option<&'static Driver> {
    DRIVERS
        .iter()
        .find(|driver| driver.language == language && driver.name == name)
}

/// The drivers of `language` that load values, which a `driver` setting may name.
///
/// ```
/// use sqlty_drivers::{valued, Language};
/// let names: Vec<_> = valued(Language::Python).map(|d| d.name).collect();
/// assert_eq!(names, ["asyncpg", "psycopg", "pymysql", "sqlite3"]);
/// ```
pub fn valued(language: Language) -> impl Iterator<Item = &'static Driver> {
    DRIVERS
        .iter()
        .filter(move |driver| driver.language == language && !driver.values.is_empty())
}

/// The driver of `language` that composes queries from parts.
///
/// ```
/// use sqlty_drivers::{composer, Language};
/// assert_eq!(composer(Language::Python).and_then(|d| d.composes), Some("psycopg.sql"));
/// ```
pub fn composer(language: Language) -> Option<&'static Driver> {
    all()
        .iter()
        .find(|driver| driver.language == language && driver.composes.is_some())
}

/// The driver of `language` whose values `dialect` gets by default; a dialect no driver
/// serves gets PostgreSQL's.
///
/// ```
/// use sqlty_drivers::{by_dialect, Language};
/// let name = |dialect| by_dialect(Language::TypeScript, dialect).map(|d| d.name);
/// assert_eq!((name("mysql"), name("duckdb")), (Some("mysql2"), Some("postgres")));
/// ```
pub fn by_dialect(language: Language, dialect: &str) -> Option<&'static Driver> {
    let serving = |dialect: &str| {
        let mut found = valued(language).filter(move |driver| driver.serves(dialect));
        let first = found.next()?;
        Some(found.find(|driver| driver.default).unwrap_or(first))
    };
    serving(dialect).or_else(|| serving("postgres"))
}

/// The host type the reference driver of `dialect` loads the SQL type `sql` as, where it
/// differs from the dialect's own mapping.
///
/// ```
/// use sqlty_drivers::{baseline, Language};
/// assert_eq!(baseline(Language::Python, "sqlite", "DATE"), Some("str"));
/// assert_eq!(baseline(Language::Python, "duckdb", "DATE"), None);
/// ```
pub fn baseline(language: Language, dialect: &str, sql: &str) -> Option<&'static str> {
    valued(language)
        .find(|driver| driver.default && driver.serves(dialect))?
        .values
        .iter()
        .filter(|values| values.baseline)
        .flat_map(|values| values.reads)
        .find(|(known, _)| *known == sql)
        .and_then(|(_, host)| host.first().copied())
}

/// The driver of `language` and its call entry that declare the qualified function `name`.
///
/// ```
/// use sqlty_drivers::{function, Language};
/// let (driver, call) = function(Language::Python, "sqlty.drivers.psycopg.execute").unwrap();
/// assert_eq!((driver.name, call.query), ("psycopg", 1));
/// ```
pub fn function(language: Language, name: &str) -> Option<(&'static Driver, &'static Call)> {
    DRIVERS
        .iter()
        .filter(|driver| driver.language == language)
        .flat_map(|driver| driver.calls.iter().map(move |call| (driver, call)))
        .find(|(_, call)| call.functions.contains(&name))
}

impl Driver {
    /// Whether it connects to `dialect`, spelled in any case (`postgresql` is `postgres`).
    pub fn serves(&self, dialect: &str) -> bool {
        let dialect = canonical(dialect);
        self.dialects
            .iter()
            .any(|known| known.eq_ignore_ascii_case(dialect))
    }

    /// The placeholders it binds in `dialect`.
    pub fn placeholders(&self, dialect: &str) -> Placeholders {
        let dialect = canonical(dialect);
        let style = |name: &str| {
            self.placeholders
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(name))
                .map(|(_, style)| *style)
        };
        style(dialect)
            .or_else(|| style("default"))
            .unwrap_or(Placeholders::Native)
    }

    /// Whether it, or its `call`, does `behaviour`.
    pub fn does(&self, behaviour: Behaviour, call: Option<&Call>) -> bool {
        self.behaviours.contains(&behaviour)
            || call.is_some_and(|call| call.behaviours.contains(&behaviour))
    }

    /// The SQL types it loads as its own host types, in definition order, besides the
    /// baseline of its dialects.
    pub fn reads(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        self.values
            .iter()
            .filter(|values| !values.baseline)
            .flat_map(|values| {
                values
                    .reads
                    .iter()
                    .filter_map(|(sql, host)| Some((*sql, *host.first()?)))
            })
    }

    /// The host types the SQL type `sql`, of kind `kind`, loads as in `dialect`: by its name,
    /// else its kind.
    pub fn read(
        &self,
        dialect: &str,
        sql: &str,
        kind: Option<&str>,
    ) -> Option<&'static [&'static str]> {
        let keys = std::iter::once(sql).chain(kind);
        self.lookup(|values| values.reads, dialect, keys)
    }

    /// Whether it fails to read a value of the SQL type `sql` in `dialect`, spelled without
    /// sizes; an array of a type it cannot read is one.
    ///
    /// ```
    /// use sqlty_drivers::{find, Language};
    /// let prisma = find(Language::TypeScript, "prisma").unwrap();
    /// assert!(prisma.unreadable("postgres", "ARRAY<INTERVAL>"));
    /// assert!(!prisma.unreadable("postgres", "ARRAY<TEXT>"));
    /// ```
    pub fn unreadable(&self, dialect: &str, sql: &str) -> bool {
        let element = sql
            .strip_prefix("ARRAY<")
            .and_then(|rest| rest.strip_suffix('>'));
        let nested = element.is_some_and(|element| element.starts_with("ARRAY<"));
        nested && self.does(Behaviour::FlatArrays, None)
            || self
                .values_in(dialect)
                .flat_map(|values| values.unreadable)
                .any(|known| *known == sql || Some(*known) == element)
    }

    /// The host type of an element of an array of `sql`, where it differs from [`Self::read`].
    pub fn array(&self, dialect: &str, sql: &str) -> Option<&'static [&'static str]> {
        self.lookup(|values| values.arrays, dialect, [sql])
    }

    /// Host types a parameter of `sql` also binds from.
    pub fn binds(&self, dialect: &str, sql: &str) -> Option<&'static [&'static str]> {
        self.lookup(|values| values.binds, dialect, [sql])
    }

    /// The host type of a value that MySQL computes, where it differs from [`Self::read`], by
    /// the first of `keys`, a SQL type or its kind, that a table names.
    pub fn computed(&self, dialect: &str, keys: &[&str]) -> Option<&'static [&'static str]> {
        self.lookup(|values| values.computed, dialect, keys.iter().copied())
    }

    /// Whether its codec `name` decodes the SQL type `sql`, of kind `kind`; `None` for a codec
    /// no table names.
    pub fn decodes(&self, name: &str, sql: &str, kind: Option<&str>) -> Option<bool> {
        let codecs = self.codecs.iter().find(|c| c.names.contains(&name))?;
        Some(
            codecs
                .decodes
                .iter()
                .any(|known| *known == sql || Some(*known) == kind),
        )
    }

    /// The codec to declare a column of the SQL type `sql`, of kind `kind`, with.
    pub fn codec(&self, sql: &str, kind: Option<&str>) -> Option<&'static str> {
        let find = |key: &str| {
            let mut codecs = self.templates.codecs.iter();
            codecs.find(|(known, _)| *known == key).map(|(_, id)| *id)
        };
        find(sql).or_else(|| find(kind?))
    }

    /// The host type of a value stored as the Python type `class`.
    pub fn class(&self, class: &str) -> Option<&'static str> {
        self.values
            .iter()
            .flat_map(|values| values.classes)
            .find(|(known, _)| *known == class)
            .map(|(_, host)| *host)
    }

    /// The host type of a value no table names.
    pub fn otherwise(&self) -> Option<&'static str> {
        self.values.iter().find_map(|values| values.otherwise)
    }

    fn values_in<'d>(&self, dialect: &'d str) -> impl Iterator<Item = &'static Values> + 'd {
        let dialect = canonical(dialect);
        self.values.iter().filter(move |values| {
            values.dialects.is_empty()
                || values
                    .dialects
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(dialect))
        })
    }

    fn lookup<'k>(
        &self,
        table: impl Fn(&Values) -> Table,
        dialect: &str,
        keys: impl IntoIterator<Item = &'k str>,
    ) -> Option<&'static [&'static str]> {
        let find = |key: &str| {
            self.values_in(dialect)
                .flat_map(&table)
                .find(|(known, _)| *known == key)
                .map(|(_, host)| *host)
        };
        keys.into_iter().find_map(find)
    }

    /// Whether it refuses a text value for a parameter of host type `expected`, a strict type
    /// or a generic of one (`list` covers `list[int]`).
    pub fn refuses_text_for(&self, expected: &str) -> bool {
        let generic = expected.split_once('[').map_or(expected, |(name, _)| name);
        self.sends
            .iter()
            .any(|sends| sends.strict.contains(&expected) || sends.strict.contains(&generic))
    }

    /// Whether it encodes parameters as the type the server inferred for them.
    pub fn encodes_inferred(&self) -> bool {
        self.sends.iter().any(|sends| !sends.strict.is_empty())
    }

    /// The SQL type it sends a value of the host type `host` with, when it sends one.
    pub fn sent_type(&self, host: &str) -> Option<&'static str> {
        self.sends
            .iter()
            .flat_map(|sends| sends.types)
            .find(|(known, _)| *known == host)
            .map(|(_, sql)| *sql)
    }
}

fn canonical(dialect: &str) -> &str {
    if dialect.eq_ignore_ascii_case("postgresql") {
        "postgres"
    } else {
        dialect
    }
}
