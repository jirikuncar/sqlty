//! Allocations of one query's typing, counted on this thread, are recorded: a rise is a copy or a
//! store on the hot path, a fall lowers the record.

#![cfg(not(coverage_nightly))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use sqlty_sql::analyzer::{analyze_query, load_schema_with_skipped};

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

const SCHEMA: &str = "CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL, email TEXT);
CREATE TABLE orders (id INT PRIMARY KEY, user_id INT NOT NULL REFERENCES users (id), total NUMERIC);";

#[test]
fn typing_a_query_allocates_its_recorded_count() {
    let schema = load_schema_with_skipped(SCHEMA, "postgres").0;
    let cases = [
        ("SELECT id, name FROM users WHERE id = $1", 229),
        (
            "SELECT u.name, count(o.id) AS n, sum(o.total) FROM users u LEFT JOIN orders o ON o.user_id = u.id WHERE u.email LIKE $1 GROUP BY u.name",
            580,
        ),
        (
            "WITH big AS (SELECT user_id FROM orders WHERE total > $1) SELECT name FROM users WHERE id IN (SELECT user_id FROM big)",
            470,
        ),
    ];
    let found: Vec<(usize, usize)> = cases
        .iter()
        .map(|&(sql, most)| {
            analyze_query(sql, "postgres", Some(&schema));
            (
                allocations(|| drop(analyze_query(sql, "postgres", Some(&schema)))),
                most,
            )
        })
        .collect();
    let changed: Vec<_> = found.iter().filter(|(n, most)| n != most).collect();
    assert!(
        changed.is_empty(),
        "allocations (found, recorded): {found:?}"
    );
}
