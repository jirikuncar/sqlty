# Divergences

Where code, docs or records disagree with the specification on main `ca8cb16`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

## D11. A `LATERAL` item reads the columns of an outer join as never NULL

`r[sql.nullability.sound]`: `q` is nullable for all that reads it after `p LEFT JOIN q`. Today
`LATERAL (SELECT q.name AS n) x` types `x.n` as `str` in PostgreSQL, and the server returns NULL.
Closes with stage A of [null origins](../plans/2026-12-29-null-origins.md).

## D12. `nullable-write` does not judge every value by its origin

`r[diagnostics.rules.nullable-write]`: a written value is reported exactly when its origin is
`query`. Today a value that itself holds a parameter (`nickname || %s`) is not judged, nor a set
operation with one in a branch, nor a column of an outer join in the source of a `MERGE`; and a
column that `USING`, `NATURAL`, a `FULL JOIN` key or a `MERGE` source proves not NULL is reported.
Closes with stages A and B of [null origins](../plans/2026-12-29-null-origins.md).
