# MySQL `--sql` Marker

MySQL only reads `--` followed by whitespace as a comment. sqlty drops the
`--sql` marker line before parsing, so these queries are typed in MySQL too.

The marker is still part of the query: `SQL[T]` is a `str`, and the driver
sends it to the server unchanged. MySQL and MariaDB servers reject a query
that starts with `--sql` followed by a newline (error 1064), so
`mysql-sql-marker` reports it, and `-- sql` is the marker to use.

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL);
```

## Rewrite

The space form `--sql SELECT ...` is a comment in every dialect, with nothing
after it to parse, so `c` stays unwrapped.

```python
a = "--sql\nSELECT id, name FROM users"
b = """--sql
SELECT id, UPPER(name) AS shout FROM users WHERE name LIKE 'a%%'"""
c = "--sql SELECT id FROM users"
# rewritten: a = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten: b = SQL[tuple[int, str]]("""--sql
# rewritten: SELECT id, UPPER(name) AS shout FROM users WHERE name LIKE 'a%%'""")
# rewritten: c = "--sql SELECT id FROM users"
```

## Diagnostics

`mysql-sql-marker` reports the `--sql` marker, and the `-- sql` marker is only
type checked. A wrapper split over lines by a formatter is reported on the
string's line. The marker line may end with blanks or a `--` comment, in either
spelling.

```python
from sqlty import SQL

# error: [mysql-sql-marker] "MySQL reads "--sql" as an expression, not a comment; use "-- sql""
# error: [narrow-type] "SQL[tuple[str, str]] should be SQL[tuple[int, str]]"
a = SQL[tuple[str, str]]("--sql\nSELECT id, name FROM users")

# error: [narrow-type] "SQL[tuple[str, str]] should be SQL[tuple[int, str]]"
b = SQL[tuple[str, str]]("-- sql\nSELECT id, name FROM users")

c = SQL[tuple[int]](
    "--sql\nSELECT CAST(1 AS SIGNED) AS n",  # error: [mysql-sql-marker]
)
# error: [mysql-sql-marker] "MySQL reads "--sql" as an expression, not a comment; use "-- sql""
d = SQL[tuple[int]]("""--sql -- users
SELECT CAST(1 AS SIGNED) AS n""")
e = SQL[tuple[int]]("""-- sql -- users
SELECT CAST(1 AS SIGNED) AS n""")
```

## The `-- sql` marker

`-- sql` followed by a line break is a comment in every dialect, and sqlty reads
it as the marker: it wraps, strips and checks these strings as it does `--sql`.

```python
a = "-- sql\nSELECT id, name FROM users"
b = """-- sql
SELECT id FROM users"""
c = "-- sql query notes"
# rewritten: a = SQL[tuple[int, str]]("-- sql\nSELECT id, name FROM users")
# rewritten: b = SQL[tuple[int]]("""-- sql
# rewritten: SELECT id FROM users""")
# rewritten: c = "-- sql query notes"
```

```python
from sqlty import SQL

a = SQL[tuple[int, str]]("-- sql\nSELECT id, name FROM users")
# stripped: a = "-- sql\nSELECT id, name FROM users"
```

## Fix

`sqlty check --fix` turns `--sql` into `-- sql` in plain string literals, the
only change it makes to string content besides `inline-sql-comment` and
`select-star`.

```python
a = "--sql\nSELECT CAST(1 AS SIGNED) AS n"
b = """--sql
SELECT CAST(1 AS SIGNED) AS n"""
c = f"--sql\nSELECT {a}"
# fixed: from sqlty import SQL
# fixed: a = SQL[tuple[int]]("-- sql\nSELECT CAST(1 AS SIGNED) AS n")
# fixed: b = SQL[tuple[int]]("""-- sql
# fixed: SELECT CAST(1 AS SIGNED) AS n""")
# fixed: c = f"--sql\nSELECT {a}"
```

## Rule set to ignore

```toml
[tool.sqlty.rules]
mysql-sql-marker = "ignore"
```

```python
from sqlty import SQL

# error:
a = SQL[tuple[int]]("--sql\nSELECT CAST(1 AS SIGNED) AS n")
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT CAST(1 AS SIGNED) AS n")
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL[tuple[int]]("--sql\nSELECT CAST(1 AS SIGNED) AS n")
```

## Formatter layout and trailing comments

A wrapper split over lines by a formatter is fixed on the string's line.
The marker line may end with blanks or a `--` comment, in either spelling.

```python
from sqlty import SQL

a = SQL[tuple[int]](
    "--sql\nSELECT CAST(1 AS SIGNED) AS n",
)
b = """--sql -- users
SELECT CAST(1 AS SIGNED) AS n"""
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL[tuple[int]](
# fixed:     "-- sql\nSELECT CAST(1 AS SIGNED) AS n",
# fixed: )
# fixed: b = SQL[tuple[int]]("""-- sql -- users
# fixed: SELECT CAST(1 AS SIGNED) AS n""")
```
