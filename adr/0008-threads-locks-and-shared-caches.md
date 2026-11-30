# 0008. Threads, locks and shared caches

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

Checking runs on a shared rayon pool, from Python threads and on free-threaded builds. A thread that waits on the pool runs other jobs, so a lock held across that wait can deadlock. Caches shared between threads must give the same answer whichever thread fills them first.

## Decisions

- Schema loading runs on the shared thread pool and never while the directory-config lock is held, because a load waits on the pool, which may be running another load that needs the same lock. `load_directory` drops the lock before `Directory::new` and re-takes it to store the result. [rust/crates/sqlty-project/src/settings.rs:170](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-project/src/settings.rs#L170), [rust/crates/sqlty-project/src/workspace.rs:689](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-project/src/workspace.rs#L689)
- Statement batches are parsed on the rayon pool while the previous batch is applied, so at most two parsed batches are held in memory. The parallel mode is only for callers that hold no lock and run outside any lazy initializer another pool job may wait on, because a thread waiting on the pool runs other jobs and could deadlock. [rust/crates/sqlty-sql/src/catalog/read.rs:88](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/read.rs#L88)
- `Workspace::open` and `Workspace::update` load the settings directory of every module they add, so later passes may index `self.directories` by a module's parent directory without a fallback. [rust/crates/sqlty-project/src/workspace.rs:875](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-project/src/workspace.rs#L875)
- The pyclasses are frozen and the only global state is the schema cache behind a `Mutex`, so the module runs without the GIL on free-threaded builds. [rust/crates/sqlty-ext/src/lib.rs:2156](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-ext/src/lib.rs#L2156)
- Parsed schemas are cached, most recently used first, because callers pass the same few schemas repeatedly and parsing a large one costs about a millisecond. [rust/crates/sqlty-ext/src/lib.rs:100](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-ext/src/lib.rs#L100)
- The schema cache is not locked while parsing, so a slow schema does not hold up callers of other schemas. Two threads may parse the same schema and the first to finish is kept. [rust/crates/sqlty-ext/src/lib.rs:125](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-ext/src/lib.rs#L125)
- The schema cache test is a single test, because the cache is a process-wide static and a second test filling it would evict the entries the first expects to find. [rust/crates/sqlty-ext/src/lib.rs:2279](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-ext/src/lib.rs#L2279)
- The thread that reads types holds one lock, as the Python `HelperIndex` does, so another thread never sees a module half read. [rust/crates/sqlty-python/src/index.rs:183](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/index.rs#L183)
- Type lookups past the re-export hop limit are not cached, and cached results are `None` past it, so a result never depends on which module asked first. [rust/crates/sqlty-python/src/index.rs:669](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/index.rs#L669)
- The type oracle's resolver uses a reentrant lock held while a cycle sentinel is cached, so only the thread that set the sentinel can read it and other threads never see a half-resolved name as unknown. [tests/type_oracle/resolver.py:26](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/type_oracle/resolver.py#L26)
- Thread tests compute expected results after the concurrent run, single-threaded, so the concurrent workers start with a cold cache and exercise the cache-miss race. [tests/test_threads.py:64](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_threads.py#L64)

## Consequences

No code waits on the pool while holding a lock. New global state is immutable or behind the existing `Mutex`, or the free-threaded build loses its guarantee. A cache's result is the same whichever thread fills it; `tests/test_threads.py` checks that.
