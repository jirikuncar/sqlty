//! A class deriving from one to three real classes: Rust knows its row type exactly where
//! CPython's `type()` builds it (layout conflicts, MRO errors, duplicate or invalid bases).

use std::sync::Arc;

use proptest::prelude::*;
use sqlty_python::types::extract::extract_type_definitions;
use sqlty_python::types::symbols::Source;

use crate::draw::{check, Draw};
use crate::engine::VERSION;
use crate::python;

const HEAD: &str = "import datetime, uuid, decimal, ipaddress\nfrom typing import Any, TypedDict\n";

const REAL: &[&str] = &[
    "int",
    "str",
    "float",
    "bool",
    "bytes",
    "complex",
    "object",
    "list",
    "dict",
    "set",
    "frozenset",
    "tuple",
    "Any",
    "None",
    "datetime.date",
    "datetime.datetime",
    "datetime.time",
    "datetime.timedelta",
    "uuid.UUID",
    "decimal.Decimal",
    "ipaddress.IPv4Address",
    "ipaddress.IPv6Address",
    "ipaddress.IPv4Interface",
    "ipaddress.IPv6Interface",
    "ipaddress.IPv4Network",
    "ipaddress.IPv6Network",
];

fn same(bases: &[&str]) -> Result<(), TestCaseError> {
    let class = format!("{HEAD}class C({}): ...\n", bases.join(", "));
    let built = python::run(&class);
    let source = format!("{class}class Row(TypedDict):\n    c: C\n");
    let parsed = Source::new(source, VERSION).expect("the module parses");
    let found = extract_type_definitions(&Arc::new(parsed), None, None);
    let known = found
        .get("Row")
        .expect("Row is read")
        .field_types
        .get("c")
        .is_some_and(Option::is_some);
    prop_assert_eq!(known, built.is_ok(), "{:?}", built);
    Ok(())
}

#[test]
fn bases_are_known_where_python_builds_the_class() {
    check(
        |d: &mut Draw<'_>| d.list(1, 3, |d| d.pick(REAL)),
        |bases| same(&bases),
    );
}
