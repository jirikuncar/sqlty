# `DROP ... CASCADE` in the schema

PostgreSQL drops the views that read a dropped table, view or column, so a query of such a view
fails: `relation "order_refs" does not exist`.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## A dropped column takes its views

`schema.sql`:

```sql
CREATE TABLE orders (id BIGINT PRIMARY KEY, legacy_ref TEXT, total NUMERIC NOT NULL);
CREATE VIEW order_refs AS SELECT id, legacy_ref FROM orders;
CREATE VIEW ref_ids AS SELECT id FROM order_refs;
CREATE VIEW filtered AS SELECT id FROM orders WHERE legacy_ref IS NOT NULL;
CREATE VIEW everything AS SELECT * FROM orders;
CREATE MATERIALIZED VIEW stored AS SELECT legacy_ref FROM orders;
CREATE VIEW totals AS SELECT total FROM orders;
CREATE VIEW counted AS SELECT count(*) AS n FROM orders;
ALTER TABLE orders DROP COLUMN legacy_ref CASCADE;
```

```sql
SELECT id FROM order_refs
-- inferred: None

SELECT id FROM ref_ids
-- inferred: None

SELECT id FROM filtered
-- inferred: None

SELECT id FROM everything
-- inferred: None

SELECT legacy_ref FROM stored
-- inferred: None

SELECT total FROM totals
-- inferred: tuple[decimal.Decimal]

SELECT n FROM counted
-- inferred: tuple[int]
```

## A query of a removed view is reported

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE orders (id BIGINT PRIMARY KEY, legacy_ref TEXT);
CREATE VIEW order_refs AS SELECT id, legacy_ref FROM orders;
ALTER TABLE orders DROP COLUMN legacy_ref CASCADE;
```

```python
from sqlty import SQL

# error: [unknown-table] "table `order_refs` is not defined in the schema"
q = SQL("--sql\nSELECT id FROM order_refs")
```

## A dropped table or view takes its views

`schema.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY);
CREATE TABLE teams (id BIGINT PRIMARY KEY);
CREATE VIEW user_count AS SELECT count(*) AS n FROM users;
CREATE VIEW nested AS WITH u AS (SELECT id FROM users) SELECT t.id FROM teams t WHERE t.id IN (SELECT id FROM u);
CREATE VIEW team_ids AS SELECT id FROM teams;
CREATE VIEW top_teams AS SELECT id FROM team_ids;
DROP TABLE users CASCADE;
DROP VIEW team_ids CASCADE;
```

```sql
SELECT n FROM user_count
-- inferred: None

SELECT id FROM nested
-- inferred: None

SELECT id FROM top_teams
-- inferred: None

SELECT id FROM teams
-- inferred: tuple[int]
```

## A view follows renames, and what it no longer reads does not count

`schema.sql`:

```sql
CREATE TABLE orders (id BIGINT PRIMARY KEY, ref TEXT, note TEXT);
CREATE VIEW refs AS SELECT ref FROM orders;
CREATE VIEW replaced AS SELECT ref AS value FROM orders;
CREATE OR REPLACE VIEW replaced AS SELECT note AS value FROM orders;
CREATE VIEW starred AS SELECT * FROM orders;
ALTER TABLE orders ADD COLUMN extra TEXT;
ALTER TABLE orders DROP COLUMN extra CASCADE;
ALTER TABLE orders RENAME COLUMN ref TO reference;
ALTER TABLE orders RENAME TO purchases;
ALTER TABLE purchases DROP COLUMN reference CASCADE;
CREATE VIEW refs_again AS SELECT note FROM purchases;
```

```sql
SELECT ref FROM refs
-- inferred: None

SELECT id FROM starred
-- inferred: None

SELECT value FROM replaced
-- inferred: tuple[str | None]

SELECT note FROM refs_again
-- inferred: tuple[str | None]
```

## Without `CASCADE` the view stays

PostgreSQL refuses the statement, so the view is still there. `sqlty breaking` reports the
migration ([`rejected-migration`](../../../../docs/reference/rules/rejected-migration.md)).

`schema.sql`:

```sql
CREATE TABLE orders (id BIGINT PRIMARY KEY, legacy_ref TEXT);
CREATE VIEW order_refs AS SELECT id, legacy_ref FROM orders;
ALTER TABLE orders DROP COLUMN legacy_ref;
```

```sql
SELECT legacy_ref FROM order_refs
-- inferred: tuple[str | None]
```

## A view written before its table

The view is created with the table it waits for, after the `CASCADE`.

`schema.sql`:

```sql
CREATE VIEW late_ids AS SELECT id FROM late;
DROP TABLE IF EXISTS late CASCADE;
CREATE TABLE late (id BIGINT PRIMARY KEY);
```

```sql
SELECT id FROM late_ids
-- inferred: tuple[int]
```

## Other databases

MySQL accepts `CASCADE` and ignores it.

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE teams (id BIGINT PRIMARY KEY);
CREATE VIEW team_ids AS SELECT id FROM teams;
CREATE VIEW top_teams AS SELECT id FROM team_ids;
DROP VIEW team_ids CASCADE;
```

```sql
SELECT id FROM top_teams
-- inferred: tuple[int]
```
