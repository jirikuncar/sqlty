use std::borrow::{Borrow, Cow};
use std::hash::Hash;

use rustc_hash::FxHashMap;

use sqlparser::ast::{DataType, Ident, ObjectName};

use crate::analyzer::SqlDialect;

pub(super) fn lookup_key<'a, K: Borrow<str> + Hash + Eq, T>(
    map: &'a FxHashMap<K, T>,
    path: &[String],
    name: &str,
) -> Option<&'a str> {
    if name.contains('.') {
        return map.get_key_value(name).map(|(key, _)| key.borrow());
    }
    let schemas = std::iter::once("pg_catalog").chain(path.iter().map(String::as_str));
    KEY.with_borrow_mut(|key| {
        for schema in schemas {
            key.clear();
            key.push_str(schema);
            key.push('.');
            key.push_str(name);
            if let Some((found, _)) = map.get_key_value(key.as_str()) {
                return Some(found.borrow());
            }
        }
        None
    })
}

thread_local! {
    static KEY: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

pub(super) fn type_key(dt: &DataType, dialect: SqlDialect) -> Option<String> {
    match dt {
        DataType::Custom(name, modifiers) if modifiers.is_empty() => Some(name_key(name, dialect)),
        _ => None,
    }
}

pub(crate) fn fold(ident: &Ident, dialect: SqlDialect) -> String {
    folded(ident, dialect).into_owned()
}

pub(crate) fn folded(ident: &Ident, dialect: SqlDialect) -> Cow<'_, str> {
    if matches!(dialect, SqlDialect::Postgres(_)) && ident.quote_style.is_some() {
        Cow::Borrowed(&ident.value)
    } else {
        lowercase(&ident.value)
    }
}

pub(crate) fn lowercase(text: &str) -> Cow<'_, str> {
    if text
        .bytes()
        .any(|byte| byte.is_ascii_uppercase() || !byte.is_ascii())
    {
        Cow::Owned(text.to_lowercase())
    } else {
        Cow::Borrowed(text)
    }
}

pub(super) fn parts(name: &ObjectName, dialect: SqlDialect) -> Vec<String> {
    name.0
        .iter()
        .filter_map(|part| part.as_ident())
        .map(|ident| fold(ident, dialect))
        .collect()
}

pub(super) fn key_of(parts: &[String], dialect: SqlDialect) -> String {
    let keep = if matches!(dialect, SqlDialect::Postgres(_)) {
        2
    } else {
        1
    };
    parts[parts.len().saturating_sub(keep)..].join(".")
}

pub(super) fn name_key(name: &ObjectName, dialect: SqlDialect) -> String {
    let keep = if matches!(dialect, SqlDialect::Postgres(_)) {
        2
    } else {
        1
    };
    let idents = || name.0.iter().filter_map(|part| part.as_ident());
    let skip = idents().count().saturating_sub(keep);
    let mut key = String::new();
    for (i, ident) in idents().skip(skip).enumerate() {
        if i > 0 {
            key.push('.');
        }
        if matches!(dialect, SqlDialect::Postgres(_)) && ident.quote_style.is_some() {
            key.push_str(&ident.value);
        } else if ident.value.is_ascii() {
            key.extend(ident.value.chars().map(|c| c.to_ascii_lowercase()));
        } else {
            key.push_str(&ident.value.to_lowercase());
        }
    }
    key
}

pub(super) fn schema_for_new(path: &[String]) -> &str {
    path.iter()
        .map(String::as_str)
        .find(|schema| !matches!(*schema, "$user" | "pg_catalog" | "pg_temp"))
        .unwrap_or("public")
}
