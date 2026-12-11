# Statistics

Every query is counted once: marked strings, helper calls and driver calls, a query with
variants once, and statements without rows in their own bucket.

```console
$ sqlty check --statistics --warn dynamic-query .
? 1
app/db.py:19: [unknown-column] column `nope4` does not exist in `users`
app/queries.py:9: [unknown-column] column `nope1` does not exist in `users`
app/queries.py:13: [param-count-mismatch] call is missing parameter 'id'
app/queries.py:17: [unknown-column] column `nope3` does not exist in `users` (variant: line 18)
app/queries.py:23: [unknown-column] column `nope5` does not exist in `users` (variant: line 15 of app.db)
app/queries.py:27: [unknown-column] column `nope0` does not exist in `users`
Found 6 error(s)
Queries: 6 (0 typed, 3 partially typed, 3 without rows, 0 unparsed, 0 skipped)

```
