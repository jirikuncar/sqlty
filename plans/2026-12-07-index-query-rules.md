# Index-aware query rules: leading-wildcard `LIKE` and `OR` joins

Two cases from the #1328 epic comment, checked on PostgreSQL 16 before writing a line:

| Query | Indexes | Plan |
|-------|---------|------|
| `WHERE name LIKE '%42'` | B-tree, `text_pattern_ops` | Seq Scan, even with `enable_seqscan = off` |
| same | `gin (name gin_trgm_ops)` | Bitmap Index Scan |
| `JOIN orders o ON u.id = o.user_id OR u.name = o.ref` | `orders(user_id)`, `orders(ref)` | Nested Loop, inner BitmapOr |
| same | `orders(user_id)`, `orders(total, ref)` | BitmapOr, but the `ref` probe reads the whole index per row |
| `... OR o.ref <> u.bio`, `... OR lower(o.ref) = u.bio` | `orders(ref)` | Join Filter over two Seq Scans |
| same | `orders(user_id)` and `users` pk + `users(name)` | Nested Loop, `users` is the inner side |
| same | `orders(user_id)` and `users` pk only | Nested Loop, Join Filter over two Seq Scans |

## Steps

1. Catalog: read every `CREATE INDEX` (columns, expression parts, method) into the table,
   drop it on `DROP INDEX`. Check: catalog tests through `sqlty-sql`'s public API.
2. `leading-wildcard-like` (query, `warn`, PostgreSQL): `col [I]LIKE '%…'` or `'_…'`
   (also `'%' || x`) on a column whose table has a B-tree index (primary key, unique key or
   `CREATE INDEX`) or hash index leads, and no index of another method reads it.
3. `unindexed-or-join` (query, `warn`, PostgreSQL): a join condition `A OR B` over two
   tables, with no equality beside it relating the joined table to another, where neither
   possible inner table has, for every branch, a bare column equated with the other table
   that leads a B-tree or hash index or is in a `pg_trgm` index. Repeated branches count once.
4. Rule pages (mdtest stories), `tests/mdtest/check/*.md`, Rust tests in
   `sqlty-sql/tests/`. Check: `cargo test -p sqlty-sql`, pytest on the new mdtests.
5. `make bench-ab` against the merge base: neutral within noise, output identical.
6. Fuzz: `rust/fuzz/tests/properties/indexes.rs`, a model of the generated DDL and a
   PostgreSQL `EXPLAIN` oracle (`enable_seqscan = off`).

Other dialects report nothing until their planners are checked the same way.

Follow-up: PostgreSQL rejects `FULL JOIN ... ON a OR b` outright (only merge- or hash-joinable
conditions); reporting that is a separate rule.
