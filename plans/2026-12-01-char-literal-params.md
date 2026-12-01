# Literal parameters against CHAR(n) columns

> **Status:** stage 1 in review. Issue: [#1611](https://github.com/jirikuncar/sqlty/issues/1611).

PostgreSQL compares and stores a `CHAR(n)` value without its trailing spaces, and returns it
padded to `n`. The fuzz property `literal_parameters_are_reported_where_the_column_rejects_them`
(`rust/fuzz/tests/properties/typing.rs`) only asks sqlty to report a subset of what the server
rejects for `CHAR(n)`; the goal is equality.

## Stage 1: trailing spaces

A parameter of a `CHAR(n)` column is compared with the column's values without its trailing
spaces, in `params-type-mismatch` (`Literal` members of `P`) and `param-type-mismatch` (string
arguments). Check: `tests/mdtest/check/param_literals.md`, "A CHAR(n) column".

## Stage 2: value sets of other lengths

The catalog keeps a `CHECK ... IN` set as `SchemaColumn.values` only when it is the column's
`Literal` type (`narrowed` in `catalog/columns.rs`). For `CHAR(n)` that needs every value to be
`n` characters, since a shorter one comes back padded. A `CHECK (v IN ('pending', 'paid'))` on
`CHAR(8)` so has no set, and no parameter is judged.

`values` cannot simply hold the set: `value_set`, `narrowed_values` and UNION/COALESCE typing
read it as the column's `Literal`, and would type `SELECT v ... WHERE v = 'paid'` as
`Literal['paid']` where the row holds `'paid    '`.

Design: a separate `checked: Option<Arc<[Value]>>` on `SchemaColumn` and `Typed`, the values a
write or comparison must match (unpadded for `CHAR`), set from the CHECK for every type and
equal to `values` where both exist. The parameter hint (`params.rs`), `literal-write`
(`dml.rs`), `unmatched-literal` and member naming read `checked`; row typing keeps `values`.
`ALTER TABLE ... DROP CONSTRAINT` clears both. Then `judged` in the property goes, and the
property requires `reported == rejected`.

The fuzz pool of `limited` should then draw `CHAR(n)` sets with values padded to `n` (`'ab  '` in `CHAR(4)`), which today keep no set at `CHAR(8)`.
