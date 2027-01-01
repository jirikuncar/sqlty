use std::borrow::{Borrow, Cow};
use std::hash::Hash;
use std::sync::LazyLock;

use rustc_hash::{FxHashMap, FxHashSet};

use sqlparser::ast::{DataType, Ident, ObjectName};

use crate::analyzer::SqlDialect;

pub(super) fn lookup_key<'a, K: Borrow<str> + Hash + Eq, T>(
    map: &'a FxHashMap<K, T>,
    path: &[String],
    name: &str,
) -> Option<&'a str> {
    if map.is_empty() {
        return None;
    }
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

const PG_CATALOG_TYPES: &str =
    "aclitem any anyarray anycompatible anycompatiblearray anycompatiblemultirange \
    anycompatiblenonarray anycompatiblerange anyelement anyenum anymultirange \
    anynonarray anyrange bit bool box bpchar bytea char cid cidr circle cstring date \
    datemultirange daterange event_trigger fdw_handler float4 float8 gtsvector \
    index_am_handler inet int2 int2vector int4 int4multirange int4range int8 \
    int8multirange int8range internal interval json jsonb jsonpath language_handler line \
    lseg macaddr macaddr8 money name numeric nummultirange numrange oid oidvector path \
    pg_brin_bloom_summary pg_brin_minmax_multi_summary pg_ddl_command pg_dependencies \
    pg_lsn pg_mcv_list pg_ndistinct pg_node_tree pg_snapshot point polygon record \
    refcursor regclass regcollation regconfig regdictionary regnamespace regoper \
    regoperator regproc regprocedure regrole regtype table_am_handler text tid time \
    timestamp timestamptz timetz trigger tsm_handler tsmultirange tsquery tsrange \
    tstzmultirange tstzrange tsvector txid_snapshot unknown uuid varbit varchar void xid \
    xid8 xml";

static PG_CATALOG_TYPE: LazyLock<FxHashSet<&str>> =
    LazyLock::new(|| PG_CATALOG_TYPES.split(' ').collect());

fn is_pg_catalog_type(name: &str) -> bool {
    PG_CATALOG_TYPE.contains(name)
}

pub(super) fn type_key(dt: &DataType, dialect: SqlDialect) -> Option<String> {
    match dt {
        DataType::Custom(name, modifiers) if modifiers.is_empty() => Some(name_key(name, dialect)),
        _ => None,
    }
}

pub(super) fn lookup_type<'a, K: Borrow<str> + Hash + Eq, T>(
    map: &'a FxHashMap<K, T>,
    path: &[String],
    dt: &DataType,
    dialect: SqlDialect,
) -> Option<&'a str> {
    let name = type_key(dt, dialect)?;
    let builtin = dialect == SqlDialect::POSTGRES && is_pg_catalog_type(&name);
    let listed = path.iter().position(|schema| schema == "pg_catalog");
    let searched = if builtin {
        listed.unwrap_or(0)
    } else {
        path.len()
    };
    lookup_key(map, path.get(..searched)?, &name)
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

fn key_parts(dialect: SqlDialect) -> usize {
    match dialect {
        SqlDialect::Postgres(_) => 2,
        _ => 1,
    }
}

pub(super) fn key_of(parts: &[String], dialect: SqlDialect) -> String {
    parts[parts.len().saturating_sub(key_parts(dialect))..].join(".")
}

pub(super) fn name_key(name: &ObjectName, dialect: SqlDialect) -> String {
    let idents = || name.0.iter().filter_map(|part| part.as_ident());
    let skip = idents().count().saturating_sub(key_parts(dialect));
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
