//! What analysis may allocate.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use sqlty_sql::analyzer::{analyze_select, load_schema_with_skipped, Schema};

struct CountingAllocator;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|count| count.set(count.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn analysis_allocations(sql: &str, schema: &Schema) -> usize {
    let analyzed = || analyze_select(sql, "postgres", Some(schema)).is_some();
    assert!(analyzed(), "{sql}");
    let before = ALLOCATIONS.with(Cell::get);
    analyzed();
    ALLOCATIONS.with(Cell::get) - before
}

#[test]
fn a_join_stays_under_its_allocation_cap() {
    let tables: String = (0..=16)
        .map(|n| format!("CREATE TABLE t{n} (id INT PRIMARY KEY, next_id INT NOT NULL);"))
        .collect();
    let (schema, _) = load_schema_with_skipped(&tables, "postgres");
    let allocations = |kind: &str, joins: usize| {
        let joined: String = (1..=joins)
            .map(|n| format!(" {kind} t{n} ON t{n}.id = t{}.next_id", n - 1))
            .collect();
        let sql = format!("SELECT t0.id FROM t0{joined}");
        analysis_allocations(&sql, &schema)
    };
    for (kind, cap) in [("JOIN", 90), ("LEFT JOIN", 95)] {
        let per_join = (allocations(kind, 16) - allocations(kind, 4)) / 12;
        assert!(per_join < cap, "{per_join} allocations per {kind}");
    }
}

#[test]
fn a_case_split_stays_under_its_allocation_cap() {
    let ddl = "CREATE TABLE t (kind TEXT NOT NULL, a INT, b INT, c INT, d INT);";
    let (schema, _) = load_schema_with_skipped(ddl, "postgres");
    let allocations = |arms: usize| {
        let split: Vec<String> = (0..arms).map(|n| format!("kind = 'k{n}'")).collect();
        let known = "a > 0 AND b > 0 AND c > 0 AND d > 0";
        let sql = format!("SELECT a FROM t WHERE {known} AND ({})", split.join(" OR "));
        analysis_allocations(&sql, &schema)
    };
    let per_case = (allocations(16) - allocations(4)) / 12;
    assert!(per_case < 110, "{per_case} allocations per case");
}
