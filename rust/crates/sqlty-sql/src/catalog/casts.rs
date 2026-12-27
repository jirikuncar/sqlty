use sqlparser::ast::DataType;

use crate::analyzer::type_column_name;

include!(concat!(env!("OUT_DIR"), "/pg_casts.rs"));

pub(super) struct Builtin {
    name: &'static str,
    automatic: &'static [&'static str],
    explicit: &'static [&'static str],
}

const STRINGS: [&str; 4] = ["bpchar", "name", "text", "varchar"];

pub(super) struct Type {
    pub(super) array: bool,
    pub(super) scalar: Scalar,
}

pub(super) enum Scalar {
    Builtin(&'static Builtin),
    Enum(String),
}

impl Scalar {
    fn is_string(&self) -> bool {
        matches!(self, Scalar::Builtin(ty) if STRINGS.contains(&ty.name))
    }
}

pub(super) enum Cast {
    Automatic,
    Explicit,
    ThroughText,
    Missing,
}

pub(super) fn builtin(ty: &DataType) -> Option<Scalar> {
    let name = type_column_name(ty);
    let name = match name.as_str() {
        "smallserial" | "serial2" => "int2",
        "serial" | "serial4" => "int4",
        "bigserial" | "serial8" => "int8",
        name => name,
    };
    let at = BUILTINS.binary_search_by(|ty| ty.name.cmp(name)).ok()?;
    BUILTINS.get(at).map(Scalar::Builtin)
}

pub(super) fn between(old: &Type, new: &Type) -> Cast {
    match (old.array, new.array) {
        (true, true) | (false, false) => scalars(&old.scalar, &new.scalar),
        (true, false) if new.scalar.is_string() => Cast::Automatic,
        (false, true) if old.scalar.is_string() => Cast::Explicit,
        _ => Cast::Missing,
    }
}

fn scalars(old: &Scalar, new: &Scalar) -> Cast {
    let (automatic, explicit) = match (old, new) {
        (Scalar::Builtin(old), Scalar::Builtin(new)) => (
            old.name == new.name || old.automatic.contains(&new.name),
            old.explicit.contains(&new.name),
        ),
        (Scalar::Enum(old), Scalar::Enum(new)) if old != new => return Cast::ThroughText,
        (Scalar::Enum(_), Scalar::Enum(_)) => (true, false),
        _ => (false, false),
    };
    match (automatic || new.is_string(), explicit || old.is_string()) {
        (true, _) => Cast::Automatic,
        (_, true) => Cast::Explicit,
        _ => Cast::Missing,
    }
}
