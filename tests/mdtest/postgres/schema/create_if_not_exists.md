# IF NOT EXISTS and OR REPLACE

As in PostgreSQL, `CREATE ... IF NOT EXISTS` keeps what is already there, and
`CREATE OR REPLACE` replaces it.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER);
CREATE TABLE IF NOT EXISTS users (id TEXT, name TEXT);
CREATE TABLE IF NOT EXISTS orders (id INTEGER);

CREATE TABLE things (id INTEGER, name TEXT);
CREATE VIEW ids AS SELECT id FROM things;
CREATE VIEW IF NOT EXISTS ids AS SELECT id, name FROM things;
CREATE VIEW names AS SELECT id FROM things;
CREATE OR REPLACE VIEW names AS SELECT id, name FROM things;

CREATE FUNCTION f() RETURNS integer LANGUAGE sql AS 'SELECT 1';
CREATE OR REPLACE FUNCTION f() RETURNS text LANGUAGE sql AS 'SELECT ''a''';
```

## CREATE TABLE IF NOT EXISTS

```sql
SELECT * FROM users
-- inferred: tuple[int | None]
```

```sql
SELECT * FROM orders
-- inferred: tuple[int | None]
```

## CREATE VIEW IF NOT EXISTS and OR REPLACE

```sql
SELECT * FROM ids
-- inferred: tuple[int | None]
```

```sql
SELECT * FROM names
-- inferred: tuple[int | None, str | None]
```

## CREATE OR REPLACE FUNCTION

```sql
SELECT f()
-- inferred: tuple[str | None]
```
