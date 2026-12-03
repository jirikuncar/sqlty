# rejected-query

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE t (i INT, d DATE, ts TIMESTAMPTZ, b BOOLEAN NOT NULL, tx TEXT, n NUMERIC, iv INTERVAL, tm TIME);
```

## Results of different type categories

Numbers, dates and timestamps promote; a string literal, `NULL` and a parameter
take the type of the other results. `SELECT *` with no `FROM` selects no columns.

```python
from sqlty import SQL

# error: [rejected-query] "CASE types TEXT and INT cannot be matched"
a = SQL("--sql\nSELECT CASE WHEN b THEN tx ELSE i END FROM t")
# error: [rejected-query] "CASE types BOOLEAN and INT cannot be matched"
b = SQL("--sql\nSELECT CASE WHEN b THEN true ELSE 1 END FROM t")
# error: [rejected-query] "CASE types INTERVAL and TIME cannot be matched"
c = SQL("--sql\nSELECT CASE WHEN b THEN iv ELSE tm END FROM t")
# error: [rejected-query] "argument types INT and DATE cannot be matched"
d = SQL("--sql\nSELECT coalesce(i, d) FROM t")
# error: [rejected-query] "`SELECT *` with no FROM selects no columns"
e = SQL("--sql\nSELECT *")

# The types promote.
f = SQL("--sql\nSELECT greatest(i, n), coalesce(d, ts), coalesce(d, '2020-01-01') FROM t")
g = SQL("--sql\nSELECT coalesce(i, $1), CASE WHEN b THEN NULL ELSE d END FROM t")
```

## JSON and UUID match no other category

`json`, `jsonb` and `uuid` are user-defined types (category `U`) to PostgreSQL,
which never match a string or a number: `COALESCE types jsonb and text cannot
be matched`. `json` and `jsonb` cast to each other, and a string literal or a
parameter takes their type.

`schema.sql`:

```sql
CREATE TABLE d (j JSONB, js JSON, u UUID, tx TEXT, i INT, b BOOLEAN NOT NULL);
```

```python
from sqlty import SQL

# error: [rejected-query] "argument types JSONB and TEXT cannot be matched"
v1 = SQL("--sql\nSELECT coalesce(j, tx) FROM d")
# error: [rejected-query] "argument types UUID and TEXT cannot be matched"
v2 = SQL("--sql\nSELECT coalesce(u, tx) FROM d")
# error: [rejected-query] "CASE types JSONB and TEXT cannot be matched"
v3 = SQL("--sql\nSELECT CASE WHEN b THEN j ELSE tx END FROM d")
# error: [rejected-query] "argument types UUID and JSONB cannot be matched"
v4 = SQL("--sql\nSELECT coalesce(u, j) FROM d")
# error: [rejected-query] "argument types JSON and INT cannot be matched"
v5 = SQL("--sql\nSELECT coalesce(js, i) FROM d")

v6 = SQL("--sql\nSELECT coalesce(j, js), coalesce(u, 'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11'), coalesce(j, '{}'), coalesce(u, $1) FROM d")
```

A rejected expression has no type:

```sql
SELECT coalesce(j, tx) AS a, CASE WHEN b THEN u ELSE tx END AS c FROM d
-- columns: a: None (None)
-- columns: c: None (None)
```

## Numbered parameters that skip a number

PostgreSQL cannot type a `$n` the query does not use, so a gap below the highest
`$n` is rejected: `could not determine data type of parameter $2`.

```python
from sqlty import SQL

# error: [rejected-query] "query skips parameter $2"
a = SQL("--sql\nSELECT i FROM t WHERE tx = $1 AND i > $3")
# error: [rejected-query] "query skips parameters $1, $3-$5"
b = SQL("--sql\nSELECT $2::int, $6::int, $2::int")
c = SQL("--sql\nSELECT $2::int, $1::int")
```

A `$n` in a function body is the function's argument, and `PREPARE` declares its parameters.
A query that mixes `%s` with `$n` is not judged:

```python
from sqlty import SQL

# error:
a = SQL("--sql\nCREATE FUNCTION f(a int, b int) RETURNS int LANGUAGE sql RETURN $2")
b = SQL("--sql\nPREPARE p(int, int) AS SELECT $2")
c = SQL("--sql\nSELECT %s::int, $3::int")
d = SQL("--sql\nSELECT $$%s$$, %s::int")
```

## SQLite

Only PostgreSQL judges the types of results: SQLite converts them. `SELECT *` with no `FROM`
selects no columns. A hex literal is a 64-bit integer, in two's complement. sqlite3 binds
`NULL` to a `?n` the query skips.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

a = SQL("--sql\nSELECT CASE WHEN b THEN tx ELSE i END FROM t")
# error: [rejected-query] "`SELECT *` with no FROM selects no columns"
b = SQL("--sql\nSELECT *")
# error: [rejected-query] "hex literal too big: 0x1FFFFFFFFFFFFFFFF"
c = SQL("--sql\nSELECT 0x1FFFFFFFFFFFFFFFF")
d = SQL[tuple[int, bytes]]("--sql\nSELECT 0xFFFFFFFFFFFFFFFF, X'AB'")
e = SQL("--sql\nSELECT ?1, ?3")
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

```python
from sqlty import SQL

# error: [rejected-query] "`SELECT *` with no FROM selects no columns"
a = SQL("-- sql\nSELECT *")
```

## DuckDB

```toml
[tool.sqlty]
dialect = "duckdb"
```

```python
from sqlty import SQL

# error: [rejected-query] "`SELECT *` with no FROM selects no columns"
a = SQL("--sql\nSELECT *")
# error: [rejected-query] "query skips parameter $2"
b = SQL("--sql\nSELECT $1::int, $3::int")
# error: [rejected-query] "query skips parameter $2"
c = SQL("--sql\nSELECT ?1::int, ?3::int")
```

## ClickHouse reads system.one

```toml
[tool.sqlty]
dialect = "clickhouse"
```

```python
from sqlty import SQL

# error:
a = SQL("--sql\nSELECT *")
```
