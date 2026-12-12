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
    /// The host types it loads SQL types as, overriding the dialect's reference driver.
    pub values: &'static [Values],
    /// The host types it sends typed, so it refuses text for them.
    pub sends: &'static [Sends],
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

impl Driver {
    /// Whether it connects to `dialect`.
    pub fn serves(&self, dialect: &str) -> bool {
        self.dialects.contains(&dialect)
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
