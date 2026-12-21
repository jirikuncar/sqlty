# Named files

A named file is checked with the project modules it imports, transitively; only the named
files are reported. `redundant-optional` needs every query of the project, so it is not
reported for named files.

```console
$ sqlty check
? 1
app/fragments.py:14: [unknown-column] column `own_bad` does not exist in `users`
app/repo.py:5: [param-count-mismatch] query has 2 parameters, the call passes 1
app/service.py:9: [column-type-mismatch] User.id is str but query column 'id' infers int
app/service.py:10: [unknown-column] column `nope` does not exist in `users`
app/service.py:11: [unknown-column] column `nope` does not exist in `users`
app/service.py:12: [unknown-column] column `missing_col` does not exist in `users` (variant: line 10 of app.fragments)
app/service.py:14: [redundant-optional] Alone.name is str | None but query column 'name' is never NULL
lib/service.py:5: [column-type-mismatch] Item.id is str but query column 'id' infers int
Found 7 error(s), 1 warning(s)

$ sqlty check --statistics app/service.py
? 1
app/service.py:9: [column-type-mismatch] User.id is str but query column 'id' infers int
app/service.py:10: [unknown-column] column `nope` does not exist in `users`
app/service.py:11: [unknown-column] column `nope` does not exist in `users`
app/service.py:12: [unknown-column] column `missing_col` does not exist in `users` (variant: line 10 of app.fragments)
Found 4 error(s)
Queries: 7 (5 typed, 2 partially typed, 0 without rows, 0 unparsed, 0 skipped)
Variants: 2 in 1 queries (2 typed, 0 partially typed, 0 without rows, 0 unparsed)

$ sqlty check app/repo.py lib/service.py
? 1
app/repo.py:5: [param-count-mismatch] query has 2 parameters, the call passes 1
lib/service.py:5: [column-type-mismatch] Item.id is str but query column 'id' infers int
Found 2 error(s)

$ sqlty check app/models.py

```
