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

`uuidv7` arrived in PostgreSQL 18, so its rule does not hold for 17 and no rule types the
column.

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

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
schema = "mysql.sql"
version = ">=8.0"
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
SELECT uuidv7() AS r, upper('a') AS u
-- columns: r: None (None)
-- columns: u: str (TEXT)
-- docs: u: https://www.postgresql.org/docs/17/functions-string.html#FUNCTIONS-STRING-SQL
```
