# 0002. Schema loading stays linear

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

A schema is a list of DDL statements in any order, often thousands of them, and sometimes hostile. Statements refer to tables defined later, and each `ALTER`, index or `LIKE` touches a whole table. A naive loader copies a table per statement and retries per statement, which is quadratic in time and memory.

## Decisions

- Statements change a table in place instead of calling `set_relation` with a changed copy, where the operation cannot fail halfway or touch another table. A statement per column, key, index or trigger would otherwise copy the whole table each time. [rust/crates/sqlty-sql/src/catalog/alter.rs:163](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/alter.rs#L163), [rust/crates/sqlty-sql/src/catalog/loader.rs:372](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/loader.rs#L372)
- Statements waiting on later ones are retried per pass, but past `MAX_RETRIED` the rest are treated as stuck, because a chain written backwards would otherwise take quadratic time. [rust/crates/sqlty-sql/src/catalog/loader.rs:417](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/loader.rs#L417)
- When loading is stuck, SQLTy gives up on tables first (an unknown table lets dependent statements through), then the rest, and only then reads views against what exists. Each step takes every statement of its kind at once, so a pass is never repeated per statement. [rust/crates/sqlty-sql/src/catalog/loader.rs:422](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/loader.rs#L422)
- Loading must stay linear in the number of statements: 4x the statements may cost under 5x the allocations. An earlier version that copied per statement made it more than 10x. [rust/crates/sqlty-sql/src/catalog/mod.rs:1671](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/mod.rs#L1671)
- All relations together may hold at most about 1 GB of columns beyond those the schema could spell out, since a table built `LIKE` a wide one copies its columns and a short schema could otherwise fill memory. [rust/crates/sqlty-sql/src/catalog/loader.rs:253](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/loader.rs#L253)
- The loader's retries are capped in bytes, besides the schema's own length, so repeated passes cannot take unbounded time. [rust/crates/sqlty-sql/src/catalog/loader.rs:261](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/loader.rs#L261)
- The loader stops after a cap on columns written, counting a table's width for each `ALTER` or index, because statements that copy a table could otherwise take a short schema minutes. Real schemas write a few hundred thousand. [rust/crates/sqlty-sql/src/catalog/loader.rs:265](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/loader.rs#L265)
- The built-in PostgreSQL catalog is parsed once per process in a static, because parsing it costs more than most user schemas. [rust/crates/sqlty-sql/src/catalog/read.rs:547](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/read.rs#L547)
- A load shares the resolved built-in relations it leaves unchanged. After the first load in a process, a one-table schema loads in 0.16 ms instead of 1.04 ms (release build, 2026-12-27). A configured type or column type, or another flavor of PostgreSQL, resolves them for that load, because either changes the result.

## Consequences

A loader change keeps the allocation test in `catalog/mod.rs` passing: 4x the statements under 5x the allocations. New statement kinds mutate in place and count toward the column and byte caps. A cap that is hit leaves the schema partly loaded; it never panics.
