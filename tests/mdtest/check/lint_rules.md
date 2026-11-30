# Lint Rule Configuration

## Default config

A wrapped query is checked, in single and triple quotes. A `--sql SELECT ...` space form is a
SQL comment with no row type: only `inline-sql-comment` reports it, and not a space after
the marker in prose, which needs a statement after it, as `check --fix` does. A string
the wrapper misses is stale: an escaped CRLF marker, a triple-quoted string, a wrapped
string next to an unwrapped one, and concatenated or `u` strings (reported on their first
line).

```python
from sqlty import SQL, UNTYPED

# A star without a schema is an error:
# error: [select-star-no-schema] "SELECT * used but no schema available"
a = SQL[tuple[str]]("--sql\nSELECT * FROM users")
# error: [select-star-no-schema] "SELECT * used but no schema available"
b = SQL[tuple[str]]("""--sql
SELECT * FROM users""")
# error: [untyped-query] "SQL[UNTYPED] can now be SQL[tuple[int]]; run sqlty check --fix"
c = SQL[UNTYPED]("""-- sql
SELECT 1 AS n""")

# Triple-quoted wrappers are checked:
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
d = SQL[tuple[str]]("--sql\nSELECT 1 AS n")
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
e = SQL[tuple[str]]("""--sql
SELECT 1 AS n""")
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
f = SQL[tuple[str]]("""--sql\nSELECT 1 AS n""")

# error: [inline-sql-comment] ""--sql SELECT ..." treats the query as a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix"
g = SQL[tuple[int]]("--sql SELECT id::INTEGER FROM users")
msg = "--sql flag enables it"
todo = "--sql delete me later"
# error: [inline-sql-comment] ""--sql SELECT ..." treats the query as a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix"
h = "--sql DELETE FROM users"
# error: [inline-sql-comment] ""--sql SELECT ..." treats the query as a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix"
i = u"--sql select id::INTEGER from users"

table = "users"
# error: [fstring-skipped] "f-string with --sql prefix skipped (f-strings cannot be statically rewritten)"
j = f"--sql\nSELECT id FROM {table}"

# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
k = "--sql\nSELECT id::INTEGER FROM users"
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
l = "--sql\r\nSELECT 1 AS n"
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
m = """--sql
SELECT 1 AS n"""
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
n, o = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER"), "--sql\nSELECT 2::INTEGER"
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
r = ("--sql\nSELECT 1::INTEGER "
     "AS n")
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
s = u"--sql\nSELECT 2::INTEGER AS m"
```

## All rules disabled — no diagnostics

```toml
[tool.sqlty.rules]
select-star = "ignore"
select-star-no-schema = "ignore"
```

```python
from sqlty import SQL
q = SQL[tuple[str]]("--sql\nSELECT * FROM users")
# error:
```

## Star rule set to error

`schema.sql`:
```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL
);
```

```toml
[tool.sqlty]
schema = "schema.sql"
[tool.sqlty.rules]
select-star = "error"
```

```python
from sqlty import SQL
# error: [select-star] "SELECT * used — expand to explicit column list"
q = SQL[tuple[int, str]]("--sql\nSELECT * FROM users")
```

## Escaped CRLF marker with the sentinel

```toml
[tool.sqlty]
untyped = "sentinel"
```

```python
q = "--sql\r\nSELECT x, y FROM pairs"
# rewritten: q = SQL[UNTYPED]("--sql\r\nSELECT x, y FROM pairs")
```

## Marker on the second line of a triple-quoted string

`check` reports exactly the strings `rewrite` wraps.

```python
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
q = """
--sql
SELECT 1::INTEGER AS n"""
# rewritten: q = SQL[tuple[int]]("""
# rewritten: --sql
# rewritten: SELECT 1::INTEGER AS n""")
```
