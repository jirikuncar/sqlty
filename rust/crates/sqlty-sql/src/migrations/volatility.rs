use std::ops::ControlFlow;

use rustc_hash::FxHashMap;
use sqlparser::ast::{visit_expressions, Expr, Function, FunctionArguments, ObjectName};

use crate::ddl::CreatedFunction;

include!(concat!(env!("OUT_DIR"), "/pg_volatility.rs"));

enum Volatile {
    Never,
    Always,
    Arities(&'static [usize]),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Volatility {
    Volatile,
    NotVolatile,
    Unclassified,
}

const SYNTAX: [&str; 28] = [
    "coalesce",
    "current_catalog",
    "current_date",
    "current_role",
    "current_schema",
    "current_time",
    "current_timestamp",
    "current_user",
    "greatest",
    "json_array",
    "json_exists",
    "json_query",
    "json_scalar",
    "json_serialize",
    "json_value",
    "least",
    "localtime",
    "localtimestamp",
    "nullif",
    "session_user",
    "user",
    "xmlconcat",
    "xmlelement",
    "xmlforest",
    "xmlparse",
    "xmlpi",
    "xmlroot",
    "xmlserialize",
];

const EXTENSIONS: [(&str, Volatility); 32] = [
    ("armor", Volatility::NotVolatile),
    ("crypt", Volatility::NotVolatile),
    ("dearmor", Volatility::NotVolatile),
    ("decrypt", Volatility::NotVolatile),
    ("decrypt_iv", Volatility::NotVolatile),
    ("digest", Volatility::NotVolatile),
    ("encrypt", Volatility::NotVolatile),
    ("encrypt_iv", Volatility::NotVolatile),
    ("gen_random_bytes", Volatility::Volatile),
    ("gen_random_uuid", Volatility::Volatile),
    ("gen_salt", Volatility::Volatile),
    ("hmac", Volatility::NotVolatile),
    ("pgp_armor_headers", Volatility::NotVolatile),
    ("pgp_key_id", Volatility::NotVolatile),
    ("pgp_pub_decrypt", Volatility::NotVolatile),
    ("pgp_pub_decrypt_bytea", Volatility::NotVolatile),
    ("pgp_pub_encrypt", Volatility::Volatile),
    ("pgp_pub_encrypt_bytea", Volatility::Volatile),
    ("pgp_sym_decrypt", Volatility::NotVolatile),
    ("pgp_sym_decrypt_bytea", Volatility::NotVolatile),
    ("pgp_sym_encrypt", Volatility::Volatile),
    ("pgp_sym_encrypt_bytea", Volatility::Volatile),
    ("uuid_generate_v1", Volatility::Volatile),
    ("uuid_generate_v1mc", Volatility::Volatile),
    ("uuid_generate_v3", Volatility::NotVolatile),
    ("uuid_generate_v4", Volatility::Volatile),
    ("uuid_generate_v5", Volatility::NotVolatile),
    ("uuid_nil", Volatility::NotVolatile),
    ("uuid_ns_dns", Volatility::NotVolatile),
    ("uuid_ns_oid", Volatility::NotVolatile),
    ("uuid_ns_url", Volatility::NotVolatile),
    ("uuid_ns_x500", Volatility::NotVolatile),
];

pub(super) fn of_created(created: &CreatedFunction) -> Volatility {
    let said = |word: &str| created.words.iter().any(|w| w == word);
    let sql = said("return")
        || said("begin")
        || created
            .words
            .windows(2)
            .any(|w| w[0] == "language" && w[1] == "sql");
    match (said("immutable") || said("stable"), sql) {
        (true, _) => Volatility::NotVolatile,
        (false, true) => Volatility::Unclassified,
        (false, false) => Volatility::Volatile,
    }
}

pub(super) fn unstable_call(
    expr: &Expr,
    created: &FxHashMap<String, Volatility>,
) -> Option<(Volatility, String)> {
    let mut unclassified = None;
    let found = visit_expressions(expr, |e| {
        let Expr::Function(f) = e else {
            return ControlFlow::Continue(());
        };
        match call(f, created) {
            Volatility::Volatile => ControlFlow::Break(written(&f.name)),
            Volatility::Unclassified => {
                unclassified.get_or_insert_with(|| written(&f.name));
                ControlFlow::Continue(())
            }
            Volatility::NotVolatile => ControlFlow::Continue(()),
        }
    });
    match found {
        ControlFlow::Break(name) => Some((Volatility::Volatile, name)),
        ControlFlow::Continue(()) => unclassified.map(|name| (Volatility::Unclassified, name)),
    }
}

fn call(f: &Function, created: &FxHashMap<String, Volatility>) -> Volatility {
    let parts: Vec<String> = f
        .name
        .0
        .iter()
        .filter_map(|part| part.as_ident())
        .map(super::name)
        .collect();
    let last = parts.last().map_or("", String::as_str);
    let builtin = match parts.as_slice() {
        [_] => true,
        [schema, _] => schema == "pg_catalog",
        _ => false,
    };
    if builtin && SYNTAX.contains(&last) {
        return Volatility::NotVolatile;
    }
    let found = builtin
        .then(|| {
            BUILTINS
                .binary_search_by(|(name, _)| (*name).cmp(last))
                .ok()
        })
        .flatten();
    if let Some(at) = found {
        return of_builtin(&BUILTINS[at].1, f);
    }
    if let Some(volatility) = created.get(&super::unqualified(&parts)) {
        return *volatility;
    }
    EXTENSIONS
        .iter()
        .find(|(name, _)| *name == last)
        .map_or(Volatility::Unclassified, |(_, volatility)| *volatility)
}

fn of_builtin(volatile: &Volatile, f: &Function) -> Volatility {
    let always = match volatile {
        Volatile::Never => false,
        Volatile::Always => true,
        Volatile::Arities(counts) => {
            matches!(&f.args, FunctionArguments::List(list) if counts.contains(&list.args.len()))
        }
    };
    match always {
        true => Volatility::Volatile,
        false => Volatility::NotVolatile,
    }
}

fn written(name: &ObjectName) -> String {
    name.0
        .iter()
        .filter_map(|part| part.as_ident())
        .map(super::name)
        .collect::<Vec<_>>()
        .join(".")
}
