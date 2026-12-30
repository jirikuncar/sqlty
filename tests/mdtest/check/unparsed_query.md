# Lint: unparsed-query

A query that does not parse gets no row type, so nothing checks its annotation.
The `unparsed-query` rule (default: ignore) reports it and quotes sqlparser's
error. `NULL::xml IS DOCUMENT` is valid PostgreSQL that sqlparser does not read.

```toml
[tool.sqlty]
dialect = "postgres"

[tool.sqlty.rules]
unparsed-query = "warn"
```

## Queries that do not parse

A marked string, or a query passed to an annotated helper, that does not parse is reported.

Each dialect's own syntax that sqlparser does not read, such as MySQL's infix
`MOD` or SQLite's `a IS b`, is read only in that dialect. In PostgreSQL both are
syntax errors.

PostgreSQL's row-lock clauses, `SET CONSTRAINTS` and `DO` blocks, which sqlparser does not
read, are read as the closest syntax it does, so they parse. A `DO` block's code is not read.

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_value[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...

# error: [unparsed-query] "found: DOCUMENT"
q = "--sql\nSELECT NULL::xml IS DOCUMENT"

# error: [unparsed-query] "found: DOCUMENT"
n = fetch_value("SELECT NULL::xml IS DOCUMENT", str)

# error: [unparsed-query] "found: 2"
a = "--sql\nSELECT 5 MOD 2"
# error: [unparsed-query] "found: 2"
b = "--sql\nSELECT 5 IS 2"

# These parse:
r = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users FOR NO KEY UPDATE")
c = "--sql\nSET CONSTRAINTS ALL DEFERRED"
d = "--sql\nSET CONSTRAINTS orders_user_id_fkey, public.items_order_id_fkey IMMEDIATE"
e = "--sql\n-- defer FK checks\nSET CONSTRAINTS ALL DEFERRED"
f = "--sql\nBEGIN; /* defer */ SET CONSTRAINTS \"orders_fk\" DEFERRED; COMMIT"
g = "--sql\nDO $$ BEGIN PERFORM 1; END $$"
h = "--sql\nDO LANGUAGE plpgsql $body$ BEGIN RAISE NOTICE '$$'; END $body$"
i = "--sql\nDO 'BEGIN PERFORM 1; END' LANGUAGE plpgsql"
```

## Syntax the dialect lacks

SQLite has no `SELECT ... INTO`; sqlparser reads it in every dialect.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
# error: [unparsed-query] "query does not parse: unsupported in this dialect"
q = "--sql\nSELECT id INTO backup FROM users"
```

## Tuple assignments in MySQL

MySQL assigns one column at a time: `UPDATE`, `INSERT ... SET` and `ON DUPLICATE KEY UPDATE`
take `col = value` only, where sqlparser also reads `(a, b) = (...)`.

```toml
[tool.sqlty]
dialect = "mysql"
```

```python
# error: [unparsed-query] "query does not parse: unsupported in this dialect"
a = "-- sql\nUPDATE users SET (id, name) = (1, 'a')"
# error: [unparsed-query] "query does not parse: unsupported in this dialect"
b = "-- sql\nINSERT INTO users SET (id, name) = (1, 'a')"
# error: [unparsed-query] "query does not parse: unsupported in this dialect"
c = "-- sql\nINSERT INTO users (id) VALUES (1) ON DUPLICATE KEY UPDATE (id, name) = (2, 'b')"
# error: [unparsed-query] "query does not parse: unsupported in this dialect"
d = "-- sql\nWITH x AS (SELECT 1) UPDATE users SET (id, name) = (1, 'a')"
e = "-- sql\nINSERT INTO users SET id = 1, name = 'a' ON DUPLICATE KEY UPDATE name = 'b'"
```

## Statements of one string

Each statement is read on its own, so one that does not parse hides none of the others.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE orders (id integer PRIMARY KEY, name text);
```

```python
from sqlty import SQL

# error: [unknown-column] "column `nope` does not exist in `orders`"
a = "--sql\nSELECT nope FROM orders; ALTER SEQUENCE s OWNED BY orders.id"
# error: [unknown-column] "column `nope` does not exist in `orders`"
# error: [unparsed-query] "Expected: an SQL statement, found: SELEC at Line: 1, Column: 58"
b = "--sql\nSELECT nope FROM orders; ALTER SEQUENCE s OWNED BY a.id; SELEC 1"
# error: [unparsed-query] "found: SELEC at Line: 1, Column: 1"
c = "--sql\nSELEC 1; SELECT nope FROM orders"
# error: [narrow-type] "SQL[tuple[int, int]] should be SQL[tuple[int]]"
d = SQL[tuple[int, int]]("--sql\nSELECT id FROM orders WHERE id = %s; REINDEX INDEX CONCURRENTLY i")

# As in a string that parses, only the first statement is analyzed:
e = "--sql\nALTER SEQUENCE s OWNED BY orders.id; SELECT nope FROM orders"

# error: [unparsed-query] "found: SELEC"
h = "--sql\nALTER SEQUENCE s OWNED BY orders.id; SELEC 1"

# A semicolon in parentheses, a string or a body ends no statement:
f = "--sql\nCREATE RULE r AS ON INSERT TO orders DO ALSO (SELEC 1; SELEC 2)"
g = "--sql\nCOMMENT ON SEQUENCE s IS 'a; SELEC 1'; ALTER SEQUENCE s OWNED BY orders.id"
```

A `?` is a placeholder in the statements that do not parse otherwise.

```python
# error: [unknown-column] "column `nope` does not exist in `orders`"
a = "--sql\nSELECT nope FROM orders WHERE id = ?; REINDEX INDEX CONCURRENTLY i"
# error: [unknown-column] "column `nope` does not exist in `orders`"
b = "--sql\nSELECT nope FROM orders; UPDATE orders SET name = ? WHERE id = ?"
# error: [unknown-column] "column `nope` does not exist in `orders`"
# error: [unparsed-query] "found: SELEC"
c = "--sql\nSELECT nope FROM orders; SELEC ?"
# error: [unknown-column] "column `nope` does not exist in `orders`"
# error: [unparsed-query] "found: SELEC"
d = "--sql\nSELECT nope FROM orders WHERE '{}'::jsonb ? 'a'; SELEC 1"
```

## Statements no rule reads

A schema or maintenance statement that does not parse is not reported, unless it defines a query.

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

```python
a = "--sql\nDROP INDEX CONCURRENTLY IF EXISTS i"
b = "--sql\nCREATE TABLE t (a int, b int, FOREIGN KEY (a, b) REFERENCES u (a, b) ON DELETE SET NULL (b))"
c = "--sql\nALTER TABLE t ADD FOREIGN KEY (a, b) REFERENCES u (a, b) ON DELETE SET NULL (b)"
d = "--sql\nALTER DOMAIN d DROP CONSTRAINT c"
e = "--sql\nALTER SEQUENCE s OWNED BY t.id"
f = "--sql\nCREATE FUNCTION f() RETURNS SETOF integer LANGUAGE sql ROWS 1 AS $$ SELECT 1; $$"
g = "--sql\nCREATE TRIGGER t AFTER INSERT ON u FOR EACH ROW EXECUTE FUNCTION f('a-b')"
h = "--sql\nREINDEX INDEX CONCURRENTLY i"
i = "--sql\n-- keep the statistics fresh\nvacuum ANALYZE t"
j = "--sql\nDROP DATABASE IF EXISTS d WITH (FORCE)"

# error: [unparsed-query] "found: DOCUMENT"
k = "--sql\nCREATE VIEW v AS SELECT NULL::xml IS DOCUMENT"
# error: [unparsed-query] "found: DOCUMENT"
l = "--sql\nCREATE TABLE t AS (WITH x AS (SELECT 1) SELECT NULL::xml IS DOCUMENT)"
# error: [unparsed-query] "found: NULL"
m = "--sql\nEXPLAIN SELECT NULL::xml IS DOCUMENT"
# error: [unparsed-query] "found: 1"
n = "--sql\nCREATE TABLE t AS TABLE u 1 1"
```

## Queries of MySQL and MariaDB statements

MySQL needs no `AS` before the query, and MariaDB's `ANALYZE` runs one.

```toml
[tool.sqlty]
dialect = "mariadb"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

```python
# error: [unparsed-query] "found: 1"
a = "-- sql\nCREATE TABLE t SELECT id 1 FROM orders"
# error: [unparsed-query] "found: "
b = "-- sql\nANALYZE FORMAT=JSON SELECT id FROM orders"
c = "-- sql\nALTER TABLE t DISCARD TABLESPACE"
```
