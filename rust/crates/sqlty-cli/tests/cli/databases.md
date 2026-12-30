# Databases and query files

```console
$ sqlty rewrite app
$ sqlty check -v
? 1
sql/latin1.sql: not UTF-8; skipped
app/helper.py:3: [deprecated-column] `events.kind` is deprecated, it is removed after 2027-01-01
app/helper.py:4: [unknown-table] table `users` is not defined in the schema
app/reports/events.py:2: [select-star] SELECT * used — expand to explicit column list
app/reports/legacy.py:2: [select-star] SELECT * used — expand to explicit column list
app/users.py:2: [select-star] SELECT * used — expand to explicit column list
sql/events.sql:2: [unknown-column] column `nope` does not exist in `events`
sql/events.sql:5: [deprecated-column] `events.kind` is deprecated, it is removed after 2027-01-01
sql/sqlc.sql:2: [deprecated-column] `events.kind` is deprecated, it is removed after 2027-01-01
sql/events.sql: get_kinds() -> unknown
sql/events.sql: by_kind(kind: str) -> tuple[str]
sql/sqlc.sql: ByKinds(first: str, second: str) -> tuple[str]
Found 5 error(s), 3 warning(s)

$ sqlty check app/helper.py sql/events.sql
? 1
app/helper.py:3: [deprecated-column] `events.kind` is deprecated, it is removed after 2027-01-01
app/helper.py:4: [unknown-table] table `users` is not defined in the schema
sql/events.sql:2: [unknown-column] column `nope` does not exist in `events`
sql/events.sql:5: [deprecated-column] `events.kind` is deprecated, it is removed after 2027-01-01
Found 2 error(s), 2 warning(s)

$ sqlty check sql
? 1
sql/latin1.sql: not UTF-8; skipped
sql/events.sql:2: [unknown-column] column `nope` does not exist in `events`
sql/events.sql:5: [deprecated-column] `events.kind` is deprecated, it is removed after 2027-01-01
sql/sqlc.sql:2: [deprecated-column] `events.kind` is deprecated, it is removed after 2027-01-01
Found 1 error(s), 2 warning(s)

```
