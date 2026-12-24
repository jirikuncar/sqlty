//! Standard-library classes, as nominal classes built from typeshed's class graph.

use std::collections::HashMap;
use std::ops::Not;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use super::stdlib_table::{CLASSES, MODULES, VERSIONS};
use super::ty::{builtins, Class};

/// A Python version, `(major, minor)`.
pub type Version = (u8, u8);

/// `stdlib_class`: the class `module.Name` of the standard library of Python `version`;
/// `None` when that version lacks it.
///
/// A column type is itself; any other class is a stand-in deriving from the column type
/// the real one does, and from the stand-in of `enum.Enum` when it is an enum.
pub fn stdlib_class(qualname: &str, version: Version) -> Option<Arc<Class>> {
    static BUILT: LazyLock<Mutex<HashMap<&'static str, Arc<Class>>>> =
        LazyLock::new(Mutex::default);
    let b = builtins();
    if qualname.contains('.') {
        if let Some(column) = b.column(qualname) {
            return Some(Arc::clone(column));
        }
    }
    let index = CLASSES
        .binary_search_by_key(&qualname, |(name, _)| name)
        .ok()?;
    let (key, code) = CLASSES[index];
    let (module, name) = qualname.rsplit_once('.')?;
    if !available(qualname, version) {
        return None;
    }
    if let Some(found) = BUILT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key)
    {
        return Some(Arc::clone(found));
    }
    let mut bases = Vec::new();
    match code & 7 {
        1 => bases.push(Arc::clone(&b.int)),
        2 => bases.push(Arc::clone(&b.str)),
        3 => bases.push(Arc::clone(&b.dict)),
        4 => bases.push(Arc::clone(&b.any)),
        5 => bases.push(Arc::clone(&b.list)),
        _ => {}
    }
    if code & 8 != 0 {
        bases.extend(stdlib_class("enum.Enum", version));
    }
    let class = Class::new(name, module, &bases)?;
    Some(Arc::clone(
        BUILT
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(key)
            .or_insert(class),
    ))
}

/// Whether the standard library of Python `version` has the top-level module `name`.
pub fn is_module(name: &str, version: Version) -> bool {
    MODULES.binary_search(&name).is_ok() && available(name, version)
}

fn available(qualname: &str, version: Version) -> bool {
    qualname
        .match_indices('.')
        .map(|(end, _)| &qualname[..end])
        .chain([qualname])
        .all(|prefix| {
            VERSIONS
                .binary_search_by_key(&prefix, |(name, _, _)| name)
                .is_ok_and(|index| {
                    let (_, low, high) = VERSIONS[index];
                    low > version || high.is_some_and(|high| version > high)
                })
                .not()
        })
}
