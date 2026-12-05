# Aggregate and window functions where SQL forbids them

> **Status:** stage 1 shipped ([#1896](https://github.com/jirikuncar/sqlty/pull/1896)); stage 2 in review ([#1897](https://github.com/jirikuncar/sqlty/pull/1897)); stage 3 in review.

Issue: [#1868](https://github.com/jirikuncar/sqlty/issues/1868).

## Stage 1: misplaced calls are `rejected-query`

On PostgreSQL and SQLite: an aggregate in `WHERE`, `JOIN ... ON`, `GROUP BY` or
`FILTER`, an aggregate or window function in an aggregate's arguments, a window function
in `WHERE`, `GROUP BY`, `HAVING` or `FILTER`, and `row_number`, `rank`, `lag` and the
other window-only functions without `OVER`. Subqueries are their own query. Check:
`tests/mdtest/check/rejected_query.md`, and `tests/fixtures/misplaced_calls.toml`, which
records what PostgreSQL and SQLite say of each case (`scripts/refresh_misplaced_calls.py`).
Known gaps: an aggregate of outer columns in a subquery, an aggregate holding a subquery, and a
`GROUP BY` position naming an aggregate, are not reported.

## Stage 2: `HAVING` and `ORDER BY` of a grouped query

`ungrouped-column` reads `HAVING` and `ORDER BY` as it reads the select list, on
PostgreSQL, and `HAVING` alone groups the query. Check: `tests/mdtest/check/ungrouped_column.md`,
the fixture. Known gap: an ungrouped outer column inside a subquery is not reported.

## Stage 3: the `WINDOW` clause

Names in `WINDOW w AS (...)` resolve as those in `OVER (...)`, and `OVER w` without a
window `w` is `rejected-query`. Check: the mdtest and the fixture.
