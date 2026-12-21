# foreign-key-mismatch: correlated subqueries see the enclosing equalities

Tracks [#2254](https://github.com/jirikuncar/sqlty/issues/2254). Spec: the rule page
(`r[diagnostics.rules.pages]`) and `tests/mdtest/check/foreign_key_mismatch.md`
"Equalities of the enclosing query" (f-j, l, r accepted; k, m-q, s reported).

## Design

- `Analyzer` carries `enclosing: Option<Rc<Enclosing>>`, a chain: `Enclosing { parent, equal,
  pinned }` of `(source span, column)` pairs. `correlated()` and the derived-table analyzer in
  `scope_of` clone the `Rc`, nothing else.
- `select_columns` reads the select's own inner joins' `ON`, `WHERE` and `HAVING` conjuncts
  (an outer join's `ON` does not hold for an unmatched row: cases k, s) right after
  `scope_of`, before `check_references` and `projection` analyze its subqueries. Only `=`
  and `IS NOT DISTINCT FROM` between columns, or a column and a constant or parameter
  (`pinned` rules: `?`/`%s` and `NULL` never pin). The loop `Reader::subquery` runs over an
  `IN` subquery's `WHERE` becomes the one function both use (`equality`).
- `scope_of` extends the chain with each inner join's `ON` as it pushes the join, so a `LATERAL`
  (any derived table) sees the `ON` terms before it. Its select's `WHERE` is read only
  after `scope_of`, so a `LATERAL` does not see it (case q).
- `judge_composites` reads the chain only for a match that is incomplete and has an outer
  row: it builds a second `Classes` from the group plus the chain. Queries without such a
  match do no new work beyond reading their own conjuncts once.
- A row is named by its source's position in the query text, not its alias, so an alias
  the subquery reuses is not the outer row (case o).

## Hosts

Engine only (`sqlty-sql`); Python, Go, TypeScript, the playground and the LSP get it through
the engine (`r[hosts.parity]`).

## Cost

- Per `SELECT`: one pass over its top-level conjuncts, `locate` per side. No allocation
  when no side has a column.
- Per group with an incomplete match on an outer row: the chain, at most 64 entries, so
  many groups (`OR` branches) or deep nesting stay linear; without the cap 512 branches
  over 512 outer pins took 8 s. A new `scaling.rs` case: `OR` branches over outer pins.
- `make bench-ab ARGS="--scale 1,4"` and `make bench-ci`: no change expected outside
  queries with correlated subqueries.

## Hostile inputs

Deep nesting and many `OR` branches (64-entry cap), many conjuncts (one pass each), reused
aliases (rows named by source position).

## Out of scope

- The `WHERE` of the select that holds a `LATERAL` subquery (case q).
- Equalities inside `OR` branches or `IN` lists of the enclosing query (case n).

## Open question

1. Should a `LATERAL` subquery also see its select's `WHERE`?
   - a. No, only the `ON` before it (spec as written; case q reported). Recommended: one pass.
   - b. Yes: read `WHERE` conjuncts before `scope_of` with the partial scope at each
     `LATERAL`; costs a pass over `WHERE` per `LATERAL` item.
