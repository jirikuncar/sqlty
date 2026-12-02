use std::rc::Rc;

use crate::values::{self, Value as Lit};

use super::dialect::SqlDialect;
use super::operators::common_type;
use super::python_type;
use super::typed::Typed;

pub(super) fn constant(value: Lit) -> Typed {
    Typed::of_values(vec![value], None).unwrap_or(Typed::UNKNOWN)
}

pub(super) fn value_set(typed: &Typed) -> Option<Vec<Lit>> {
    typed.values.as_deref().map(<[Lit]>::to_vec)
}

pub(super) fn python_kind(typed: &Typed) -> Option<&str> {
    let python = typed.python()?;
    Some(values::base(python).unwrap_or(python))
}

pub(super) fn strip(typed: Typed, dialect: SqlDialect) -> Typed {
    let Some(kind) = typed.python().and_then(values::base) else {
        return Typed {
            values: None,
            ..typed
        };
    };
    match typed.sql {
        None => Typed::python_only(kind),
        Some(sql_type) => Typed {
            python: python_type(&sql_type, dialect).map(Rc::from),
            sql: Some(sql_type),
            values: None,
        },
    }
}

pub(super) fn merge(left: &Typed, right: &Typed, dialect: SqlDialect) -> Option<Option<Typed>> {
    let (known_left, known_right) = (value_set(left), value_set(right));
    if known_left.is_none() && known_right.is_none() {
        return None;
    }
    let plain = common_type(
        strip(left.clone(), dialect),
        strip(right.clone(), dialect),
        dialect,
    );
    let Some(plain) = plain else {
        return Some(None);
    };
    if let (Some(a), Some(b)) = (known_left, known_right) {
        let all = values::union(a, b);
        let enum_type = plain.python.is_none() && plain.sql.is_some();
        if enum_type || all.len() <= values::MAX_VALUES {
            if let Some(typed) = Typed::of_values(all, plain.sql.clone()) {
                return Some(Some(typed));
            }
        }
    }
    Some(Some(plain))
}
