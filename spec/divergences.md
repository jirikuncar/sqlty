# Divergences

Where code, docs or records disagree with the specification on main `ca8cb16`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

## D12. `nullable-write` does not judge every value by its origin

`r[diagnostics.rules.nullable-write]`: a written value is reported exactly when its origin is
`query`. Today a column of an outer join in the source of a `MERGE` is not judged, and one that
`USING`, `NATURAL`, a `FULL JOIN` key, a row comparison or a `MERGE` source proves not NULL is
reported (`r[sql.nullability.relations]`). Closes with stage B of [null origins](../plans/2026-12-29-null-origins.md).
