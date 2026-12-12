# 0007. Memory footprint

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

A large project keeps every module's tables and the whole catalog alive for the run, often on all cores. Peak memory and allocator speed decide whether `sqlty check` fits in CI. Spare hash-table capacity and inline rarely used fields multiply by the number of columns and modules.

## Decisions

- On Linux SQLTy uses mimalloc as the global allocator: `sqlty check` on all cores runs about 1.15 times faster than on glibc malloc and 7 to 10 times faster than on musl's, at the same peak memory. [rust/crates/sqlty-ext/src/lib.rs:26](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-ext/src/lib.rs#L26)
- The native `sqlty` executable uses mimalloc on every target: on the 8,000-file benchmark project on 4 cores, `check`, `rewrite`, `strip`, `format` and `complete` run 22 to 30% faster and the language server answers 10 to 28% faster than on glibc malloc, for 10 to 25% more peak memory. [rust/crates/sqlty-cli/src/main.rs:3](https://github.com/jirikuncar/sqlty/blob/main/rust/crates/sqlty-cli/src/main.rs#L3)
- mimalloc commits arena memory as pages are touched, because committing whole arenas up front on Linux raised peak memory by 50 to 90% for no speed gain. [rust/crates/sqlty-ext/src/lib.rs:32](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-ext/src/lib.rs#L32)
- Rarely used column attributes sit behind one pointer, because the loader holds several copies of each column and most columns have none. [rust/crates/sqlty-sql/src/catalog/columns.rs:34](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/columns.rs#L34)
- Per-relation source and comment data sits behind a pointer, because most relations have none. [rust/crates/sqlty-sql/src/catalog/loader.rs:177](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/loader.rs#L177)
- The catalog's name index holds the catalog's own keys rather than copies: two pointers per name, with one allocation shared by the map, both sorted orders and the sources. [rust/crates/sqlty-sql/src/catalog/index.rs:488](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/index.rs#L488)
- Maps read after they are built are kept as sorted slices, because every module holds its tables for the whole run and a hash table would keep its spare capacity for each of them. [rust/crates/sqlty-python/src/frozen.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/frozen.rs#L1)
- The CLI ends the process with `os._exit` instead of letting the interpreter free what the run built, as mypy's `hard_exit` does, because freeing the index of a large project takes about as long as checking it. [src/sqlty/_cli.py:70](https://github.com/jirikuncar/sqlty/blob/92f4106/src/sqlty/_cli.py#L70)

## Consequences

A new per-column or per-relation field that is usually empty goes behind the existing pointer. Allocator settings change only with a measurement of time and peak memory on all cores. Anything that must happen at exit (flushing output) happens before `os._exit`.
