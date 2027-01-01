//! What analysis may allocate.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use sqlty_sql::analyzer::{analyze_select, load_schema_with_skipped};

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

#[test]
fn a_join_stays_under_its_allocation_cap() {
    let tables: String = (0..=16)
        .map(|n| format!("CREATE TABLE t{n} (id INT PRIMARY KEY, next_id INT NOT NULL);"))
        .collect();
    let (schema, _) = load_schema_with_skipped(&tables, "postgres");
    let allocations = |joins: usize| {
        let joined: String = (1..=joins)
            .map(|n| format!(" JOIN t{n} ON t{n}.id = t{}.next_id", n - 1))
            .collect();
        let sql = format!("SELECT t0.id FROM t0{joined}");
        let analyzed = || analyze_select(&sql, "postgres", Some(&schema)).unwrap();
        analyzed();
        let before = ALLOCATIONS.with(Cell::get);
        analyzed();
        ALLOCATIONS.with(Cell::get) - before
    };
    let per_join = (allocations(16) - allocations(4)) / 12;
    assert!(per_join < 90, "{per_join} allocations per join");
}
