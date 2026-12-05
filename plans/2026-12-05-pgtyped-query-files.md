# PgTyped query files and `IN :name` lists

> **Status:** stage 1 in review; stage 2 not started.

Issue: [#1883](https://github.com/jirikuncar/sqlty/issues/1883).

## Stage 1: `IN :name` is a list parameter

`IN <placeholder>` and `NOT IN <placeholder>` read as `= ANY(...)` and `<> ALL(...)`
in the parser input, so the parameter is `list[T]` of the compared column, in Python
strings and query files alike. Check: `tests/mdtest/postgres/params.md`,
`tests/mdtest/queries/named_queries.md`.

## Stage 2: `/* @name X */` headers

`query-format = "pgtyped"`, picked by `auto` from the first `/* @name */` comment.
`@param x -> (...)` and `@param x -> ((a, b)...)` in the header are read, and the
header and placeholder tables of `docs/guide/sql-files.md` list the format. Check: a
`## PgTyped` section in `tests/mdtest/queries/named_queries.md`.
