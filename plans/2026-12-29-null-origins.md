# Null origins

> **Status:** spec approved 2026-12-29; stage A is done.

Requirements: `r[sql.nullability.origin]`, `r[sql.nullability.relations]`,
`r[sql.nullability.server-agreement]`, `r[diagnostics.rules.nullable-write]`, D12.
It is the nullability half of the [typed SQL core](2026-12-26-typed-sql-core.md), which gives each
value its SQL type and leaves nullability beside it.

## Why

Nullability is a flag (`Nullable`, `NonNull`, `Unknown`) that each construct sets by its own code.
It does not say who brings the NULL, so `nullable-write` analyzes a query a second time, and a rule
nobody wrote down goes unnoticed. 52 queries on PostgreSQL 16, branch at `9e21275a`:

| Group | Differ | Example |
|-------|--------|---------|
| NULL typed as `str` | 2 | `person p LEFT JOIN pet q ON ..., LATERAL (SELECT q.name AS n) x` |
| Correct write reported | 12 | `JOIN ... USING (tag)`, `coalesce(p.id, q.id)` of a `FULL JOIN`, `(a, b) = (%s, %s)`, `MERGE USING (p JOIN q ...)` |
| Failing write not reported | 5 | `nickname \|\| %s`, a `UNION` with a parameter in one branch, `MERGE USING (p LEFT JOIN q ...)` |
| Parameter typed `str` | 6 | `SELECT %s::text`: by design ([adr/0011](../adr/0011-nullability-and-narrowing.md)), stays |

SQL types, 28 queries: the merged column of `USING` and `NATURAL` takes the left side's type
(`INT USING BIGINT` is `INT`, the server says `bigint`) in 5; 2 more are the untyped `NULL` of the
typed core's stage 2.

## The rules are proved

A Lean model outside the repository, like the typed core's, holds the two tables of the spec for
parameters, table functions over them, CTEs, scalar subqueries, aggregates, `[LEFT] JOIN LATERAL`,
all `USING` joins, set operations and narrowing. Proved for every database and every argument:

- a `never` column has no NULL;
- a `parameter` column has no NULL that the query brought, so silence never hides one;
- a query typed as always having a row has one.

Not proved: that a report is always right, which no analysis can promise; `GROUP BY`, `HAVING`,
recursive CTEs, windows, `RIGHT`/`FULL JOIN ... ON`, padding of `unnest` in a select list, an
aggregate over a parameter's rows, and that the Rust code follows the model. The server cases cover
those.

## How a rule changes

1. Add or change its row in the spec table and its case in `tests/fixtures/pg_nullability.toml`.
2. The case must fail before the code and pass on the server.
3. Where the model covers the construct, change it too; its queries run against the branch.

`tests/test_pg_nullability.py` judges every case from both sides and fails on a rule without one.

## Stages

Each is one pull request, after stage 2 of the typed core, which edits the same files. Stages 3 and
4 of the core do not depend on these.

| Stage | Content |
|-------|---------|
| B | Merged columns (origin and common type), `FULL JOIN` keys, row comparisons, `MERGE` sources. Closes D12. |

## Hosts

The engine changes, no host does (`r[hosts.minimal]`). New for users: `T | None` for a `LATERAL`
column over an outer join, `T` for merged columns that cannot be NULL, `int64` in Go for an
`INT USING BIGINT`, and `nullable-write` in both directions as above.

## Cost

One analysis instead of two where a `nullable-write` is found, one more byte per value elsewhere. The
limit stays 100 µs per query (`r[perf.sql]`), measured by `make bench-ab`.

## Out of scope

- A `None` argument that reaches a `NOT NULL` column through a CTE: an origin could name its
  parameters, so the host could check them.
- `WHERE q.tag IS NOT NULL` narrowing a `LATERAL` column that only renames `q.tag`: stays nullable.
- MySQL and SQLite: the same rules, no server comparison.

## Risks

- New `nullable-write` reports on `nickname || %s` and on unions; each fails on the server when the
  column is NULL.
- New reports on a bulk update without `ELSE`, `SET name = CASE WHEN id = %s THEN %s END WHERE id IN
  (%s)`: it runs when the ids match, but only the arguments know that. Main reports it with literals.
- An operator that can give NULL over a value built from a parameter and a table
  (`nullif(name || %s, '')`) counts as the query's, where today it counts as the parameter's.
