# Statistics

Every query is counted once: marked strings, helper calls and driver calls, a query with
variants once with its variants on a line of their own, and statements without rows in
their own bucket. The driver call in
`fetch_value` runs the helper's own query parameter, so its callers count instead.

```console
$ sqlty check --statistics --warn dynamic-query .
? 1
app/db.py:20: [unknown-column] column `nope4` does not exist in `users`
app/queries.py:9: [unknown-column] column `nope1` does not exist in `users`
app/queries.py:13: [param-count-mismatch] call is missing parameter 'id'
app/queries.py:17: [unknown-column] column `nope3` does not exist in `users` (variant: line 18)
app/queries.py:23: [unknown-column] column `nope5` does not exist in `users` (variant: line 16 of app.db)
app/queries.py:27: [unknown-column] column `nope0` does not exist in `users`
app/queries.py:35: [unparsed-query] query does not parse: Expected: an SQL statement, found: SELEC at Line: 1, Column: 1
app/queries.py:39: [dynamic-query] query is not a string literal, so it is not checked
app/queries.py:43: [unchecked-query] psycopg query is not built from literals only, so it is not checked
app/queries.py:47: [fstring-skipped] f-string with --sql prefix skipped (f-strings cannot be statically rewritten)
Found 7 error(s), 3 warning(s)
Queries: 11 (1 typed, 3 partially typed, 3 without rows, 1 unparsed, 3 skipped) (fstring-skipped: 1, unchecked-query: 1, dynamic-query: 1)
Variants: 4 in 2 queries (2 typed, 2 partially typed, 0 without rows, 0 unparsed)

```
