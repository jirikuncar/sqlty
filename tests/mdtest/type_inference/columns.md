# Column Analysis

`-- columns:` asserts each output column's name, Python type and SQL type.

## Columns without a type

A column with no cast and no schema has no type. Invalid SQL and statements that return no rows have no columns.

```sql
SELECT id, name FROM users
-- columns: id: None (None)
-- columns: name: None (None)
```

```sql
INVALID SQL QUERY
-- columns: None
```

```sql
INSERT INTO users VALUES (1, 'test')
-- columns: None
```

## SQL to Python type mapping

Every cast maps to a Python type and keeps its SQL type.

```sql
SELECT a::INTEGER, b::BIGINT, c::SMALLINT, d::FLOAT, e::DOUBLE, f::TEXT, g::VARCHAR, h::BOOLEAN,
       i::DATE, j::TIMESTAMP, k::TIMESTAMPTZ, l::DATETIME, m::TIME, n::TIMETZ, o::INTERVAL, p::UUID
FROM users
-- inferred: tuple[int, int, int, float, float, str, str, bool, datetime.date, datetime.datetime, datetime.datetime, datetime.datetime, datetime.time, datetime.time, datetime.timedelta, uuid.UUID]
-- columns: a: int (INT)
-- columns: b: int (BIGINT)
-- columns: c: int (SMALLINT)
-- columns: d: float (DOUBLE)
-- columns: e: float (DOUBLE)
-- columns: f: str (TEXT)
-- columns: g: str (VARCHAR)
-- columns: h: bool (BOOLEAN)
-- columns: i: datetime.date (DATE)
-- columns: j: datetime.datetime (TIMESTAMP)
-- columns: k: datetime.datetime (TIMESTAMPTZ)
-- columns: l: datetime.datetime (DATETIME)
-- columns: m: datetime.time (TIME)
-- columns: n: datetime.time (TIMETZ)
-- columns: o: datetime.timedelta (INTERVAL)
-- columns: p: uuid.UUID (UUID)
```

An aggregate keeps its own type, and a cast on it wins:

```sql
SELECT COUNT(*) FROM users
-- columns: count: int (BIGINT)
```

```sql
SELECT id::INTEGER, name::TEXT, price::FLOAT, active::BOOLEAN, COUNT(*)::INTEGER FROM products
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: price: float (DOUBLE)
-- columns: active: bool (BOOLEAN)
-- columns: count: int (INT)
```

## MySQL dialect

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT CAST(id AS SIGNED) FROM users
-- columns: CAST(id AS SIGNED): int (BIGINT)
```

## Unaliased columns in MySQL and SQLite

MySQL and SQLite name an unaliased expression by its text, as written. A column keeps
its name, also in parentheses or qualified, and MySQL names a string literal by its value.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

### MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT max(id), COUNT( * ), id  +  1, 'it''s', "dq", (ID), u.name FROM users u GROUP BY id, name
-- columns: max(id): int (INT)
-- columns: COUNT( * ): int (BIGINT)
-- columns: id  +  1: int (INT)
-- columns: it's: typing.Literal['it\'s'] (None)
-- columns: dq: str (None)
-- columns: ID: int (INT)
-- columns: name: str (TEXT)
```

```sql
SELECT ID, u.Name FROM users u
-- columns: ID: int (INT)
-- columns: Name: str (TEXT)
```

### SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

```sql
SELECT max(id), COUNT( * ), id  +  1, 'it''s', (id), u.name FROM users u GROUP BY id, name
-- columns: max(id): int (INT)
-- columns: COUNT( * ): int (BIGINT)
-- columns: id  +  1: int (INT)
-- columns: 'it''s': typing.Literal['it\'s'] (None)
-- columns: id: int (INT)
-- columns: name: str (TEXT)
```

```sql
INSERT INTO users (id, name) VALUES (1, 'a') RETURNING id * 2, upper(name), id
-- columns: id * 2: int (INT)
-- columns: upper(name): str (TEXT)
-- columns: id: int (INT)
```

## String and position functions

```sql
SELECT TRIM(name), SUBSTRING(name FROM 1 FOR 2), POSITION('a' IN name) FROM users
-- columns: btrim: str (TEXT)
-- columns: substring: str (TEXT)
-- columns: position: int (INT)
```

## Unaliased function names

Unaliased columns are named as PostgreSQL does: after the column (also under a
cast) or the function, else `?column?`. Alias columns that a row type matches
by name.

```sql
SELECT NULLIF(a::INTEGER, 0), my_fn(b), COUNT(*), count(c), LOWER(d), json_build_object('k', 1), NOT e, -f, -1 FROM t
-- columns: nullif: int | None (INT)
-- columns: my_fn: None (None)
-- columns: count: int (BIGINT)
-- columns: count: int (BIGINT)
-- columns: lower: None (None)
-- columns: json_build_object: typing.Any (JSON)
-- columns: ?column?: bool (BOOLEAN)
-- columns: ?column?: None (None)
-- columns: ?column?: int (None)
```
