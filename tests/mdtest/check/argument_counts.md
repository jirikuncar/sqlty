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

`substr` and `SUBSTRING` of one argument, which SQL's `SUBSTRING` syntax parses, are reported
too. Optional and repeated parameters, `count(*)`, named arguments and a function the schema
defines are not.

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
# error: [argument-count-mismatch]
q = SQL("--sql\nSELECT coalesce() FROM users")

# error[43:49]: [argument-count-mismatch]
q = SQL[tuple[str | None]]("--sql\nSELECT substr(name) FROM users")
# error[43:52]: [argument-count-mismatch]
q = SQL[tuple[str | None]]("--sql\nSELECT substring(name) FROM users")
r = SQL[tuple[str | None, str | None]]("--sql\nSELECT substring(name FROM 2), substring(name FOR 1) FROM users")
q = SQL[tuple[str | None, str | None, str, str | None]](
    "--sql\nSELECT ltrim(name), ltrim(name, 'x'), concat(name, name, name), lpad(id) FROM users"
)
q = SQL[tuple[int]]("--sql\nSELECT count(*) FROM users")
q = SQL[tuple[str]]("--sql\nSELECT make_interval(days => 1)::text")
r = SQL[tuple[str]]("--sql\nSELECT row_to_json(u.*)::text FROM users u")
```

A repeated parameter needs one argument, and each call is judged on its own:

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

```python
from sqlty import SQL

# error: [argument-count-mismatch] "`concat` takes at least 1 argument, got 0: concat(val1: "any"[, val2: "any", ...]) -> text"
a = SQL("--sql\nSELECT concat() FROM users")
# error: [argument-count-mismatch] "`random` takes 0 or 2 arguments, got 1: random() -> double precision; random(min: integer, max: integer) -> integer; random(min: bigint, max: bigint) -> bigint; random(min: numeric, max: numeric) -> numeric; random(min: date, max: date) -> date; random(min: timestamp, max: timestamp) -> timestamp; random(min: timestamptz, max: timestamptz) -> timestamptz"
b = SQL("--sql\nSELECT random(1)")
# error: [argument-count-mismatch] "`substr` takes 2 or 3 arguments, got 1: substr(string: text, start: integer[, count: integer]) -> text; substr(bytes: bytea, start: integer[, count: integer]) -> bytea"
c = SQL("--sql\nSELECT substring(name, 1), substr(upper(name)) FROM users")
# error: [argument-count-mismatch] "`upper` takes 1 argument, got 0: upper(text) -> text; upper(anyrange) -> anyelement; upper(anymultirange) -> anyelement"
d = SQL("--sql\nWITH c AS (SELECT upper() AS x) SELECT x FROM c")
e = SQL("--sql\nSELECT rank(1) WITHIN GROUP (ORDER BY id) FROM users")
# error: [unknown-function] "function `no_such_function` is not known to sqlty, so its result is untyped"
f = SQL("--sql\nSELECT no_such_function(1, 2) FROM users")
g = SQL("--sql\nSELECT current_date")
```

## PostgreSQL argument types

A call whose argument types fit no overload of the right count, after PostgreSQL's implicit
casts, is `rejected-query`. A parameter, a string literal or a value of a type sqlty does not
read fits any overload, and so do polymorphic and variadic parameters and a function the
schema defines.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL, born DATE, at TIME, tags TEXT[]);
CREATE FUNCTION upper(n INT) RETURNS INT LANGUAGE sql AS $$ SELECT n $$;
```

```python
from sqlty import SQL

# error: [rejected-query] "no PostgreSQL `sum` takes (TEXT)"
a = SQL("--sql\nSELECT sum(name) AS a FROM users")
# error: [rejected-query] "no PostgreSQL `avg` takes (DATE)"
b = SQL("--sql\nSELECT avg(born) AS a FROM users")
# error: [rejected-query] "no PostgreSQL `length` takes (TEXT, INT)"
c = SQL("--sql\nSELECT length(name, 2) AS a FROM users")
# error: [rejected-query] "no PostgreSQL `abs` takes (TEXT)"
d = SQL("--sql\nSELECT abs(name) AS a FROM users")
# error: [rejected-query] "no PostgreSQL `array_length` takes (TEXT, INT)"
e = SQL("--sql\nSELECT array_length(name, 1) AS a FROM users")
aggregates = SQL("--sql\nSELECT max(name), sum(id), avg(id), round(avg(id), 2), sum(at) FROM users")
rows = SQL(
    "--sql\nSELECT concat(id, name), length(name), abs(id), to_char(born, 'YYYY'), "
    "coalesce(name, 'x'), array_length(tags, 1), upper(id) FROM users WHERE lower(name) = %(name)s"
)
arrays = SQL(
    "--sql\nSELECT array_fill(true, ARRAY[3]), array_fill(id, ARRAY[3], ARRAY[2]), json_object(tags), "
    "jsonb_set(to_jsonb(id), tags, to_jsonb(id)), jsonb_extract_path(to_jsonb(id), name) FROM users"
)
# error: [rejected-query] "no PostgreSQL `json_object` takes (TEXT)"
f = SQL("--sql\nSELECT json_object(name) AS a FROM users")
```

```python
from sqlty import SQL

# error: [rejected-query] "no PostgreSQL `abs` takes (TIME)"
a = SQL("--sql\nSELECT abs(at) AS a FROM users")
# error: [rejected-query] "no PostgreSQL `lower` takes (MONEY)"
b = SQL("--sql\nSELECT lower('1'::money) AS a")
# error: [rejected-query] "no PostgreSQL `lower` takes (UUID)"
c = SQL("--sql\nSELECT lower(gen_random_uuid()) AS a")
d = SQL("--sql\nSELECT to_char(at, 'x'), sum('1'::money), sum(id) FILTER (WHERE id > 1), now() FROM users GROUP BY at")
# error: [argument-count-mismatch] "`lower` takes 1 argument, got 2: lower(text) -> text; lower(anyrange) -> anyelement; lower(anymultirange) -> anyelement"
e = SQL("--sql\nSELECT lower(name, 1) AS a FROM users")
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
# error: [argument-count-mismatch] "`substring` takes 2 or 3 arguments, got 1"
r = SQL[tuple[str | None]]("-- sql\nSELECT substring(name) FROM users")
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

# A star stands for the columns it reads, so it is not counted.
# error: [unknown-function] "function `struct_pack` is not known to sqlty"
r = SQL("--sql\nSELECT struct_pack(*) FROM users")
```

```python
from sqlty import SQL

# error: [argument-count-mismatch] "`json_serialize_sql` takes 1 to 5 arguments, got 0: json_serialize_sql(sql: VARCHAR[, skip_null: BOOLEAN[, skip_empty: BOOLEAN[, skip_default: BOOLEAN[, format: BOOLEAN]]]]) -> JSON"
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
a = SQL("--sql\nSELECT json_serialize_sql()")
# error: [argument-count-mismatch] "`make_timestamp` takes 1 or 6 arguments, got 3: make_timestamp(micros: BIGINT) -> TIMESTAMP; make_timestamp(year: BIGINT, month: BIGINT, day: BIGINT, hour: BIGINT, minute: BIGINT, seconds: DOUBLE) -> TIMESTAMP"
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
b = SQL("--sql\nSELECT make_timestamp(1, 2, 3)")
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
c = SQL("--sql\nSELECT lower(*) FROM users")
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

A type no overload takes is reported for PostgreSQL only:

```python
from sqlty import SQL

# error:
q = SQL[tuple[float | None]]("--sql\nSELECT sum(name) FROM users")
```

## Dialects without a function catalog

```toml
[tool.sqlty]
dialect = "clickhouse"
```

```python
from sqlty import SQL

q = SQL[tuple[str, str, str]]("--sql\nSELECT lower(name, 1), substr(name), substring(name) FROM users")
# error:
```
