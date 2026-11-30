# SQLite CTEs

A SQLite CTE can read a CTE written after it in the same `WITH`; PostgreSQL, MySQL and
DuckDB read only the ones before it.

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER NOT NULL, name TEXT);
```

## A CTE reads a later one

```sql
WITH a AS (SELECT x FROM b), b AS (SELECT id AS x FROM users) SELECT x FROM a
-- inferred: tuple[int]
```

```sql
WITH a AS (SELECT n FROM b), b AS (SELECT name AS n FROM c), c AS (SELECT name FROM users) SELECT n FROM a
-- inferred: tuple[str | None]
```

A CTE moved ahead of earlier ones still comes after the earlier ones it reads:

```sql
WITH a AS (SELECT x FROM c), b AS (SELECT id AS x FROM users), c AS (SELECT x FROM b) SELECT x FROM a
-- inferred: tuple[int]
```

A name a nested `WITH` binds, or a qualified table name, reads no CTE of the outer one:

```sql
WITH a AS (WITH b AS (SELECT 1 AS x) SELECT x FROM b), b AS (SELECT x FROM a) SELECT x FROM b
-- inferred: tuple[int]
```

```sql
WITH a AS (SELECT id AS x FROM main.users), users AS (SELECT x FROM a) SELECT x FROM users
-- inferred: tuple[int]
```

A subquery reads a later CTE as well:

```sql
WITH a AS (SELECT (SELECT x FROM b) AS x), b AS (SELECT id AS x FROM users) SELECT x FROM a
-- inferred: tuple[int | None]
```

A `WITH` nested in a CTE orders its own CTEs too:

```sql
WITH a AS (WITH c AS (SELECT x FROM d), d AS (SELECT name AS x FROM users) SELECT x FROM c), b AS (SELECT x FROM a) SELECT x FROM b
-- inferred: tuple[str | None]
```

```python
from sqlty import SQL

# error:
p = SQL[tuple[int]]("--sql\nWITH a AS (SELECT x FROM b), b AS (SELECT id AS x FROM users) SELECT x FROM a")
q = SQL[tuple[int]]("--sql\nWITH a AS (SELECT x FROM c), b AS (SELECT id AS x FROM users), c AS (SELECT x FROM b) SELECT x FROM a")
r = SQL[tuple[int]]("--sql\nWITH a AS (WITH b AS (SELECT 1 AS x) SELECT x FROM b), b AS (SELECT x FROM a) SELECT x FROM b")
s = SQL[tuple[int]]("--sql\nWITH a AS (SELECT id AS x FROM main.users), users AS (SELECT x FROM a) SELECT x FROM users")
```

## Later CTEs in other roles

A parameter compared with a later CTE's column is typed by it.

```sql
WITH a AS (SELECT x FROM b WHERE x = ?), b AS (SELECT id AS x FROM users) SELECT x FROM a
-- params: 1: int (INT)
```

A later CTE shadows a table of the same name.

```sql
WITH a AS (SELECT name FROM users), users AS (SELECT 1 AS name) SELECT name FROM a
-- inferred: tuple[int]
```

## A cycle

SQLite rejects CTEs that read each other with `circular reference`.

```python
from sqlty import SQL

# error: [unknown-table] "table `a` is not defined in the schema"
q = SQL("--sql\nWITH a AS (SELECT x FROM b), b AS (SELECT x FROM a) SELECT x FROM a")
```

## PostgreSQL reads only earlier CTEs

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

```python
from sqlty import SQL

# error: [unknown-table] "table `b` is not defined in the schema"
# error: [unused-cte] "CTE `b` is never read"
q = SQL[tuple[int]]("--sql\nWITH a AS (SELECT x FROM b), b AS (SELECT id AS x FROM users) SELECT x FROM a")
```
