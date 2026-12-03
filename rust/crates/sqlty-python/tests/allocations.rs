//! Allocations of one module's check, counted on this thread, are recorded: a rise is a copy or
//! a store on the hot path, a fall lowers the record.

#![cfg(not(coverage_nightly))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::Arc;

use sqlty_python::check::{module, Lint, Run};
use sqlty_python::options::Options;
use sqlty_python::rows::Settings;
use sqlty_python::rules::RuleConfig;
use sqlty_python::types::symbols::Source;
use sqlty_sql::analyzer::load_schema_with_skipped;

struct Counting;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call is forwarded to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ON.with(Cell::get) {
            COUNT.with(|count| count.set(count.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn allocations(run: impl FnOnce()) -> usize {
    COUNT.with(|count| count.set(0));
    ON.with(|on| on.set(true));
    run();
    ON.with(|on| on.set(false));
    COUNT.with(Cell::get)
}

const SCHEMA: &str = "CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL, email TEXT);";

const MODULE: &str = "from typing import NamedTuple

from sqlty import SQL


class User(NamedTuple):
    id: int
    name: str


def by_id(cursor, user_id: int) -> User | None:
    cursor.execute(SQL[User](\"--sql\\nSELECT id, name FROM users WHERE id = %s\"), (user_id,))
    return cursor.fetchone()


EMAILS = \"--sql\\nSELECT email FROM users WHERE name = %(name)s\"
";

#[test]
fn checking_a_module_allocates_its_recorded_count() {
    let schema = load_schema_with_skipped(SCHEMA, "postgres").0;
    let options = Options::new("postgres", Some(&*schema), None, false).expect("options");
    let rules = RuleConfig::from_overrides(None).expect("rules");
    let coerce = HashSet::new();
    let settings = Settings {
        options: &options,
        rules: &rules,
        index: None,
        module: None,
        coerce: &coerce,
    };
    let lint = |_: &str| -> Vec<Lint> { Vec::new() };
    let run = Run {
        settings: &settings,
        has_schema: true,
        lint: &lint,
        helpers: None,
        variants: None,
    };
    let check = || {
        let source = Source::new(MODULE, (3, 14)).map(Arc::new);
        drop(module(MODULE, source.as_ref(), &run));
    };
    check();
    let found = allocations(check);
    assert_eq!(found, 723, "allocations of a module check");
}
