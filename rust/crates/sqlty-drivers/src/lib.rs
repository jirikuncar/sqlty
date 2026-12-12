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
    /// The language its code is written in.
    pub language: Language,
    /// The package users import.
    pub package: &'static str,
    /// The dialects it connects to.
    pub dialects: &'static [&'static str],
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
    /// The classes, constructors and objects that are its connections and cursors.
    pub receivers: &'static [Receiver],
    /// The calls that run a query.
    pub calls: &'static [Call],
    /// The host types it loads SQL types as, overriding the dialect's reference driver.
    pub values: &'static [Values],
    /// The host types it sends typed, so it refuses text for them.
    pub sends: &'static [Sends],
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
    /// Its parameters are checked only in the dialects it lists.
    DialectBound,
    /// A lone value that is not a sequence or mapping binds to one `%s`.
    LoneValue,
    /// It binds `:name` placeholders from the fields of a struct or the keys of a map, and
    /// reads `::` as an escaped `:`.
    NamedParams,
    /// It returns a statement that runs the query later.
    Prepares,
    /// It runs the query of the statement it is called on.
    RunsPrepared,
    /// `None` for parameters sends the query without formatting it.
    NoneIsNoParams,
    /// A `str` or `bytes` passed as parameters is a sequence of them, not one value.
    TextIsSequence,
    /// An optional type form comes between the query and its parameters.
    TypeForm,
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

/// A group of host types a driver loads SQL types as, with one source.
#[derive(Debug)]
pub struct Values {
    /// The entry's id.
    pub id: &'static str,
    /// SQL type names, as the analyzer spells them, and the host type each loads as.
    pub reads: &'static [(&'static str, &'static str)],
}

/// Host types a driver sends typed, with one source.
#[derive(Debug)]
pub struct Sends {
    /// The entry's id.
    pub id: &'static str,
    /// Host types a parameter is encoded as, so a text value is refused for them.
    pub strict: &'static [&'static str],
}

/// The definitions of the Go drivers as the analyzer reads them: JSON with a `drivers` list,
/// each with its `name`, `calls` (`id`, `packages`, `methods`, `functions`, `type`, `dest`,
/// `dest_names`, `behaviours`) and the qualified type patterns `options`, `rewriters`,
/// `mappers`, `nullable` and `null_wrappers` (`pkg.Name`, `pkg.Prefix*`, `pkg.*`).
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

    /// The SQL types it loads as its own host types, in definition order.
    pub fn reads(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        self.values
            .iter()
            .flat_map(|values| values.reads.iter().copied())
    }

    /// Whether it refuses a text value for a parameter of host type `expected`, a strict type
    /// or a generic of one (`list` covers `list[int]`).
    pub fn refuses_text_for(&self, expected: &str) -> bool {
        let generic = expected.split_once('[').map_or(expected, |(name, _)| name);
        self.sends
            .iter()
            .any(|sends| sends.strict.contains(&expected) || sends.strict.contains(&generic))
    }
}

fn canonical(dialect: &str) -> &str {
    if dialect.eq_ignore_ascii_case("postgresql") {
        "postgres"
    } else {
        dialect
    }
}
