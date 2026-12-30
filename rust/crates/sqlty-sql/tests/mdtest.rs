//! The SQL assertions of the mdtest suite (`-- columns:`, `-- inferred:`, ...), through the
//! analyzer's public API, and its `error` ones, which `sqlty-python` maps to their lines.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::disallowed_methods,
    reason = "a test reads the suite's files and fails on a malformed one"
)]
#![allow(dead_code, reason = "the shared runner serves every crate's kinds")]

#[path = "../../../mdtest/harness.rs"]
mod harness;
#[path = "../../../mdtest/parser.rs"]
mod parser;
#[path = "../../../mdtest/python.rs"]
mod python;
#[path = "../../../mdtest/sql.rs"]
mod sql;

use harness::Runner;
use parser::{Section, Unit};

struct Sql;

const ERRORS: python::Python = python::Python {
    sqruff: None,
    version: None,
};

impl Runner for Sql {
    fn owns(&self, section: &Section, unit: &Unit, kind: &str) -> bool {
        match kind {
            "error" => ERRORS.owns(section, unit, kind),
            _ => {
                unit.lang == "sql"
                    && sql::KINDS.contains(&kind)
                    && section.setting("driver").is_none()
            }
        }
    }

    fn compute(&self, section: &Section, unit: &Unit, kind: &str) -> Result<String, String> {
        let schema = sql::schema(section, Vec::new())?;
        sql::compute(section, unit, kind, schema.as_ref())
    }

    fn diagnostics(&self, section: &Section, unit: &Unit) -> Result<Vec<harness::Found>, String> {
        ERRORS.diagnostics(section, unit)
    }
}

#[test]
fn mdtest() {
    harness::run(&Sql);
}
