# What the catalog cannot follow

Syntax sqlparser cannot read must not produce a wrong type. A table changed by a
statement the catalog cannot follow has an unknown shape: its columns get no type
and a `*` over it is left alone.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Statements the catalog cannot read

An `ALTER TABLE` it cannot read leaves the table's shape unknown. An `ALTER` of a
column that does not exist is one PostgreSQL rejects; the catalog skips the statement.
An unreadable `CREATE TABLE` is skipped, so its table is unknown.

`schema.sql`:

```sql
CREATE TABLE moved (id INTEGER);
CREATE TABLE kept (id INTEGER);
ALTER TABLE moved SET SCHEMA archive;
ALTER TABLE kept OWNER TO app;
CREATE TABLE t (a INTEGER);
ALTER TABLE t ALTER COLUMN missing TYPE TEXT;
CREATE TABLE broken (a INTEGER, b ??? );
```

```sql
SELECT id FROM moved
-- inferred: None
```

```sql
SELECT id FROM kept
-- inferred: tuple[int | None]
```

```sql
SELECT a FROM t
-- inferred: tuple[int | None]
```

```sql
SELECT a FROM broken
-- inferred: None
```

## Other dialects keep reading CREATE statements only

Dialects other than PostgreSQL, MySQL and SQLite do not follow `ALTER TABLE`
and `DROP`.

```toml
[tool.sqlty]
dialect = "duckdb"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT, name VARCHAR(20));
CREATE TABLE `shop`.`orders` (id INT, total DECIMAL(10, 2));
ALTER TABLE users ADD COLUMN age INT;
DROP TABLE orders;
```

```sql
SELECT * FROM users
-- inferred: tuple[int | None, str | None]
```

```sql
SELECT total FROM shop.orders
-- inferred: tuple[decimal.Decimal | None]
```
