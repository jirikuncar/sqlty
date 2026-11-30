---
paths:
  - "rust/crates/sqlty-sql/src/analyzer/complete.rs"
  - "rust/crates/sqlty-sql/src/catalog/**"
  - "rust/crates/sqlty-lsp/**"
  - "tests/mdtest/completion/**"
---

# Completion budget

Completion runs on every keystroke against schemas of 500+ tables, so no per-keystroke
operation may grow with the number of tables N. Tests count the catalog entries a
lookup reaches (`catalog::visited`), not time, and fail when a path starts scanning the
catalog: `lookups_do_not_depend_on_the_number_of_tables` (`catalog/index.rs`) and
`work_does_not_depend_on_the_number_of_tables` (`analyzer/complete.rs`) compare 50, 540
and 5000 tables.

| Operation | Allowed cost | Guarded by |
|-----------|--------------|------------|
| Locate the query (`query_at`) | O(log S) per request, O(file) once per buffer version | Criterion `query_at`, CodSpeed `test_completion_in_a_large_module` |
| Table prefix | O(log N + k), k capped | entry counts, Criterion and CodSpeed at 50/540/5000 tables |
| Tables linked after `JOIN` | O(K + log F + k) per table in scope, for its K foreign keys and the F of the schema | entry counts |
| `alias.` columns | O(1) + O(width of that table) | entry counts, Criterion and CodSpeed |
| Unqualified column | O(sum of the widths of the tables in scope) | entry counts, Criterion and CodSpeed |
| Column before any `FROM` | O(log C + k) for the C columns of the schema, k capped | entry counts |
| Relations by selected columns after `FROM` | O(n² × k × log C) for n selected columns: the first k relations of each column and of the prefix, each counted by binary search | entry counts |
| Index build | O(N log N + F log F + C log C) per schema load, two pointers per name, three words per foreign key and two `u32` per column | `index_shares_the_catalog_keys`, `bench-ci` `schema_load_5000` RSS |
| Hover, definition, signature help, highlighting | O(query), linear in its CTEs, `WHEN`s, nesting and statements | `sqlty-sql` `tests/scaling.rs`, Criterion at 50/540/5000 tables; `bench-ci` `lsp_*` measures them (budgeted once in the baseline) |
| Per keystroke | never O(N), never waiting behind a check | `completion_is_answered_while_a_check_runs` (`sqlty-lsp`) |
