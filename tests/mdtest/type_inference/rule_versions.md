# Rules per server version

Each inference rule names the server versions it holds for and the documentation page it
follows. With [`version`](../../../docs/reference/configuration.md#version) set, only rules
that hold for the oldest allowed version type an expression, and each link names that
version's documentation. `-- docs:` gives the link of the rule that typed a column.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, avatar BYTEA);
```

## Without a version, the newest documentation

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

```sql
SELECT upper(name) AS u, casefold(name) AS c FROM users
-- columns: u: str (TEXT)
-- columns: c: str (TEXT)
-- docs: u: https://www.postgresql.org/docs/19/functions-string.html#FUNCTIONS-STRING-SQL
-- docs: c: https://www.postgresql.org/docs/19/functions-string.html#FUNCTIONS-STRING-OTHER

SELECT uuidv7() AS r
-- columns: r: uuid.UUID (UUID)
```

## The oldest allowed version picks the rules and the documentation

`uuidv7` arrived in PostgreSQL 18, so its rule does not hold for 17: no rule types the
column, and `check` reports the call.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
version = ">=17"
```

```sql
SELECT upper(name) AS u FROM users
-- columns: u: str (TEXT)
-- docs: u: https://www.postgresql.org/docs/17/functions-string.html#FUNCTIONS-STRING-SQL

-- error: [unknown-function] "function `uuidv7` needs PostgreSQL 18; this database allows >=17"
SELECT uuidv7() AS r
-- columns: r: None (None)
```

## A version older than the rule or newer than the documentation

A link never names a version the rule does not hold for, nor one the vendor does not
publish.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
version = ">=20"
```

```sql
SELECT upper(name) AS u FROM users
-- docs: u: https://www.postgresql.org/docs/19/functions-string.html#FUNCTIONS-STRING-SQL
```

## Older than the oldest manual

A rule holds for every version unless the release that added its function is known, and a
link names the oldest manual the vendor publishes.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
version = ">=13"
```

```sql
SELECT id + 1 AS n, upper(name) AS u FROM users
-- columns: n: int (INT)
-- columns: u: str (TEXT)
-- docs: n: https://www.postgresql.org/docs/14/functions-math.html#FUNCTIONS-MATH-OP-TABLE
-- docs: u: https://www.postgresql.org/docs/14/functions-string.html#FUNCTIONS-STRING-SQL
```

## A function newer than the others of its rule

`to_bin` arrived in PostgreSQL 17 and shares a rule with functions older than 14, so on 16
the call is untyped and reported while `lpad` is typed.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
version = ">=16"
```

```sql
-- error: [unknown-function] "function `to_bin` needs PostgreSQL 17; this database allows >=16"
SELECT to_bin(id) AS b, lpad(name, 3) AS p FROM users
-- columns: b: None (None)
-- columns: p: str (TEXT)
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
schema = "mysql.sql"
version = ">=5.7"
```

`mysql.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL);
```

```sql
SELECT upper(name) AS u FROM users
-- columns: u: str (TEXT)
-- docs: u: https://dev.mysql.com/doc/refman/8.0/en/string-functions.html
```

## Without a schema

```toml
[tool.sqlty]
dialect = "postgres"
version = ">=17"
```

```sql
-- error: [unknown-function] "function `uuidv7` needs PostgreSQL 18; this database allows >=17"
SELECT uuidv7() AS r, upper('a') AS u
-- columns: r: None (None)
-- columns: u: str (TEXT)
-- docs: u: https://www.postgresql.org/docs/17/functions-string.html#FUNCTIONS-STRING-SQL
```

## A database a query names

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.databases.old]
version = ">=17"
schema = "schema.sql"
```

```sql
-- sqlty: db=old
-- error: [unknown-function] "function `uuidv7` needs PostgreSQL 18; this database allows >=17"
SELECT uuidv7() AS r, upper(name) AS u FROM users
-- columns: r: None (None)
-- columns: u: str (TEXT)
-- docs: u: https://www.postgresql.org/docs/17/functions-string.html#FUNCTIONS-STRING-SQL
```

## A database without a schema a query names

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.databases.bare]
version = ">=17"
```

```sql
-- sqlty: db=bare
-- error: [unknown-function] "function `uuidv7` needs PostgreSQL 18; this database allows >=17"
SELECT uuidv7() AS r, upper('a') AS u
-- columns: r: None (None)
-- columns: u: str (TEXT)
-- docs: u: https://www.postgresql.org/docs/17/functions-string.html#FUNCTIONS-STRING-SQL
```
