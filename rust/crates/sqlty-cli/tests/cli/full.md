# Full output

`--output-format full` prints each diagnostic with its source lines, what it reports
underlined, the related locations and the fix. `concise` is the default, and `text` is
its alias.

```console
$ sqlty check --output-format full
? 1
app/q.py:3: [unknown-column] column `nope` does not exist in `users`
 --> app/q.py:4:8
  |
4 | SELECT nope FROM users""")
  |        ^^^^

app/q.py:5: [ambiguous-column] column reference `id` is ambiguous: `users`, `orders` all have it
 --> app/q.py:6:8
  |
6 | SELECT id
  |        ^^
 ::: app/q.py:7:6
  |
7 | FROM users
  |      ----- column `id` is here
 ::: app/q.py:8:6
  |
8 | JOIN orders ON orders.user_id = users.id""")
  |      ------ column `id` is here

app/q.py:5: [narrow-type] SQL[tuple[str]] should be SQL[tuple[int]]
 --> app/q.py:5:12
  |
5 | many = SQL[tuple[str]]("""--sql
  |            ^^^^^^^^^^
  = fix:
5 - many = SQL[tuple[str]]("""--sql
5 + many = SQL[tuple[int]]("""--sql

app/q.py:9: [fstring-skipped] f-string with --sql prefix skipped (f-strings cannot be statically rewritten)
  --> app/q.py:9:11
   |
 9 | dynamic = f"""--sql
   |           ^^^^^^^^^
10 | SELECT
   | ^^^^^^
11 |  id,
   | ^^^^
...
15 | ORDER BY id
   | ^^^^^^^^^^^
16 | LIMIT 10"""
   | ^^^^^^^^^^^

app/q.py:17: [narrow-type] SQL[tuple[str]] should be SQL[tuple[datetime.datetime]]
  --> app/q.py:17:10
   |
17 | at = SQL[tuple[str]]("""--sql
   |          ^^^^^^^^^^
   = fix:
 1 + import datetime
...
17 - at = SQL[tuple[str]]("""--sql
18 + at = SQL[tuple[datetime.datetime]]("""--sql

sql/users.sql:2: [unknown-column] column `nope` does not exist in `users`
 --> sql/users.sql:2:8
  |
2 | SELECT nope FROM users;
  |        ^^^^

db/002.sql:1: [tenant-policy] `users` has row-level security without `FORCE ROW LEVEL SECURITY`, so its owner sees every tenant
 --> db/002.sql:1:1
  |
1 | ALTER TABLE users ENABLE ROW LEVEL SECURITY;
  | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

Found 5 error(s), 2 warning(s)

$ sqlty check --output-format concise app
? 1
app/q.py:3: [unknown-column] column `nope` does not exist in `users`
app/q.py:5: [ambiguous-column] column reference `id` is ambiguous: `users`, `orders` all have it
  app/q.py:7: note: column `id` is here
  app/q.py:8: note: column `id` is here
app/q.py:5: [narrow-type] SQL[tuple[str]] should be SQL[tuple[int]]
app/q.py:9: [fstring-skipped] f-string with --sql prefix skipped (f-strings cannot be statically rewritten)
app/q.py:17: [narrow-type] SQL[tuple[str]] should be SQL[tuple[datetime.datetime]]
Found 4 error(s), 1 warning(s)

$ sqlty check --output-format text app
? 1
app/q.py:3: [unknown-column] column `nope` does not exist in `users`
app/q.py:5: [ambiguous-column] column reference `id` is ambiguous: `users`, `orders` all have it
  app/q.py:7: note: column `id` is here
  app/q.py:8: note: column `id` is here
app/q.py:5: [narrow-type] SQL[tuple[str]] should be SQL[tuple[int]]
app/q.py:9: [fstring-skipped] f-string with --sql prefix skipped (f-strings cannot be statically rewritten)
app/q.py:17: [narrow-type] SQL[tuple[str]] should be SQL[tuple[datetime.datetime]]
Found 4 error(s), 1 warning(s)

```
