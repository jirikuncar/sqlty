# Argument counts

`argument-count-mismatch` reports a call of a built-in function whose arguments fit none of its
overloads, wherever it is in the query but `FROM`.

## PostgreSQL

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
CREATE FUNCTION lpad(n INTEGER) RETURNS TEXT LANGUAGE sql AS $$ SELECT n::text $$;
```

```python
from sqlty import SQL

# error: [argument-count-mismatch] "`lower` takes 1 argument, got 2: lower(text) -> text; lower(anyrange) -> anyelement; lower(anymultirange) -> anyelement"
q = SQL[tuple[str | None]]("--sql\nSELECT lower(name, 1) FROM users")
# error: [argument-count-mismatch] "`upper` takes 1 argument, got 0: upper(text) -> text; upper(anyrange) -> anyelement; upper(anymultirange) -> anyelement"
q = SQL[tuple[int | None]]("--sql\nSELECT id FROM users WHERE upper() = ''")
# error: [argument-count-mismatch] "`lower` takes no `*`, only `count` does: lower(text) -> text; lower(anyrange) -> anyelement; lower(anymultirange) -> anyelement"
q = SQL[tuple[int | None]]("--sql\nSELECT id FROM users ORDER BY lower(*)")
# error: [argument-count-mismatch] "`lower` takes no `*`, only `count` does: lower(text) -> text; lower(anyrange) -> anyelement; lower(anymultirange) -> anyelement"
q = SQL("--sql\nSELECT lower(*) FROM users")
# error: [argument-count-mismatch] "`ltrim` takes 1 or 2 arguments, got 3: ltrim(string: text[, characters: text]) -> text; ltrim(bytes: bytea, bytesremoved: bytea) -> bytea"
q = SQL[tuple[int | None]]("--sql\nSELECT id FROM users WHERE ltrim(name, 'x', 'y') = ''")
```

`substr` and `SUBSTRING` of one argument, which SQL's `SUBSTRING` syntax parses, are reported
too.

```python
from sqlty import SQL

# error: [argument-count-mismatch]
q = SQL[tuple[str | None]]("--sql\nSELECT substr(name) FROM users")
# error: [argument-count-mismatch]
q = SQL[tuple[str | None]]("--sql\nSELECT substring(name) FROM users")
# error:
r = SQL[tuple[str | None, str | None]]("--sql\nSELECT substring(name FROM 2), substring(name FOR 1) FROM users")
```

Optional and repeated parameters, `count(*)`, named arguments and a function the schema defines
are not reported.

```python
from sqlty import SQL

# error:
q = SQL[tuple[str | None, str | None, str, str | None]](
    "--sql\nSELECT ltrim(name), ltrim(name, 'x'), concat(name, name, name), lpad(id) FROM users"
)
# error:
q = SQL[tuple[int]]("--sql\nSELECT count(*) FROM users")
q = SQL[tuple[str]]("--sql\nSELECT make_interval(days => 1)::text")
r = SQL[tuple[str]]("--sql\nSELECT row_to_json(u.*)::text FROM users u")
```

## A `substr` the schema defines

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (name TEXT);
CREATE FUNCTION substr(t TEXT) RETURNS TEXT LANGUAGE sql AS $$ SELECT t $$;
```

```python
from sqlty import SQL

# error:
q = SQL[tuple[str | None]]("--sql\nSELECT substr(name) FROM users")
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

# error: [argument-count-mismatch] "`left` takes 2 arguments, got 1: left(str, len)"
q = SQL[tuple[str | None]]("-- sql\nSELECT LEFT(name) FROM users")
```

## DuckDB

```toml
[tool.sqlty]
dialect = "duckdb"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

# error: [argument-count-mismatch] "`lower` takes 1 argument, got 2: lower(string: VARCHAR) -> VARCHAR"
q = SQL[tuple[str | None]]("--sql\nSELECT lower(name, name) FROM users")
```

A star stands for the columns it reads, so it is not counted.

```python
from sqlty import SQL

# error: [unknown-function] "function `struct_pack` is not known to sqlty"
q = SQL("--sql\nSELECT struct_pack(*) FROM users")
```

## SQLite

SQLite's catalog is the forms its documentation gives, which name parameters but no types.

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

# error: [argument-count-mismatch] "`lower` takes 1 argument, got 2: lower(X)"
q = SQL[tuple[str | None]]("--sql\nSELECT lower(name, 1) FROM users")
r = SQL[tuple[str | None]]("--sql\nSELECT printf('%s', name) FROM users")
```

Arguments SQLite registers a function without are optional, and a repeated one takes one or
more.

```python
from sqlty import SQL

q = SQL[tuple[str, str, str, str]]("--sql\nSELECT date(), json_object(), json_set('{}'), char() FROM users")
r = SQL[tuple[str | None]]("--sql\nSELECT json_pretty(name, '  ') FROM users")
t = SQL[tuple[str]]("--sql\nSELECT json_object('a', 1, 'b', 2)")
# error: [argument-count-mismatch] "`coalesce` takes at least 2 arguments, got 1: coalesce(X, Y, ...)"
s = SQL[tuple[str | None]]("--sql\nSELECT coalesce(name) FROM users")
```
