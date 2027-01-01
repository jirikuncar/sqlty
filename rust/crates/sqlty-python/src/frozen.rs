//! Maps read after they are built, kept as sorted slices: every module holds its tables for
//! the whole run, and a hash table would hold its spare capacity for each of them.

use ruff_python_ast::name::Name;

/// Entries sorted by key, one per key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frozen<V>(Box<[(Name, V)]>);

/// Local names to dotted names.
pub type Table = Frozen<Name>;

impl<V> Default for Frozen<V> {
    fn default() -> Self {
        Self(Box::default())
    }
}

impl<V> Frozen<V> {
    /// The value of `key`.
    pub fn get(&self, key: &str) -> Option<&V> {
        let at = self.0.binary_search_by(|(k, _)| k.as_str().cmp(key)).ok()?;
        Some(&self.0[at].1)
    }

    /// Whether there is no entry.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The entries, by key.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&Name, &V)> {
        self.0.iter().map(|(key, value)| (key, value))
    }

    /// The keys, in order.
    pub fn keys(&self) -> impl ExactSizeIterator<Item = &Name> {
        self.0.iter().map(|(key, _)| key)
    }

    /// The values, by key.
    pub fn values(&self) -> impl ExactSizeIterator<Item = &V> {
        self.0.iter().map(|(_, value)| value)
    }
}

impl<V> FromIterator<(Name, V)> for Frozen<V> {
    fn from_iter<I: IntoIterator<Item = (Name, V)>>(pairs: I) -> Self {
        let mut entries: Vec<(Name, V)> = pairs.into_iter().collect();
        entries.reverse();
        entries.sort_by(|(a, _), (b, _)| a.cmp(b));
        entries.dedup_by(|earlier, later| earlier.0 == later.0);
        Self(entries.into_boxed_slice())
    }
}
