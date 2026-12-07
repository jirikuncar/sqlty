# Index-aware query rules: leading-wildcard `LIKE` and `OR` joins

Two cases from the #1328 epic comment, checked on PostgreSQL 16 before writing a line:

| Query | Indexes | Plan |
|-------|---------|------|
| `WHERE name LIKE '%42'` | B-tree, `text_pattern_ops` | Seq Scan, even with `enable_seqscan = off` |
| same | `gin (name gin_trgm_ops)` | Bitmap Index Scan |
| `JOIN orders o ON u.id = o.user_id OR u.name = o.ref` | `orders(user_id)`, `orders(total, ref)` | Nested Loop, inner BitmapOr (any index column) |
| same | `orders(user_id)` and `users` pk + `users(name)` | Nested Loop, `users` is the inner side |
| same | `orders(user_id)` and `users` pk only | Nested Loop, Join Filter over two Seq Scans |

## Steps

1. Catalog: read every `CREATE INDEX` (columns, expression parts, method) into the table,
   drop it on `DROP INDEX`. Check: catalog tests through `sqlty-sql`'s public API.
2. `leading-wildcard-like` (query, `ignore`, PostgreSQL): `col [I]LIKE '%…'` or `'_…'`
   (also `'%' || x`) on a column whose table has a B-tree index (primary key, unique key or
   `CREATE INDEX`) on it and no index of another method, nor any expression index.
3. `unindexed-or-join` (query, `ignore`, PostgreSQL): a join condition `A OR B` over two
   tables, with no equality conjunct beside it, where neither table has, for every branch,
   an index holding a column of it that the branch compares.
4. Rule pages (mdtest stories), `tests/mdtest/check/*.md`, Rust tests in
   `sqlty-sql/tests/`. Check: `cargo test -p sqlty-sql`, pytest on the new mdtests.
5. `make bench-ab` against the merge base: neutral within noise, output identical.

Other dialects report nothing until their planners are checked the same way.
