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

## Any clause can read the column

The views named `by_*` read `x` of `items`, the others do not; PostgreSQL 16 drops the same ones.

`schema.sql`:

```sql
CREATE TABLE items (id BIGINT NOT NULL, x BIGINT, kept BIGINT);
CREATE TABLE others (id BIGINT NOT NULL, x BIGINT);
CREATE TABLE shared (x BIGINT);
CREATE VIEW by_on AS SELECT a.id FROM items a JOIN others o ON o.id = a.x;
CREATE VIEW by_using AS SELECT a.id FROM items a JOIN others o USING (x);
CREATE VIEW by_natural AS SELECT o.id FROM shared s NATURAL JOIN items o;
CREATE TABLE plain (id BIGINT);
CREATE VIEW by_star AS SELECT * FROM items;
CREATE VIEW by_on_and_using AS SELECT p.id FROM plain p JOIN shared s ON true JOIN (SELECT items.x FROM items) d USING (x);
CREATE VIEW by_nested AS SELECT s.x AS one FROM shared s JOIN (items i JOIN plain p ON p.id = i.kept) USING (x);
CREATE VIEW by_renamed_using AS SELECT s.x FROM shared s JOIN items i (a, x, c) USING (x);
CREATE VIEW by_view_using AS SELECT s.x FROM shared s JOIN by_star a USING (x);
CREATE VIEW by_function_using AS SELECT i.id FROM items i JOIN generate_series(1, 3) g (x) USING (x);
CREATE VIEW by_rows_using AS SELECT i.id FROM items i JOIN ROWS FROM (generate_series(1, 3)) g (x) USING (x);
CREATE VIEW keeps_renamed_using AS SELECT o.id FROM others o JOIN items i (x, b, c) USING (x);
CREATE VIEW by_order AS SELECT id FROM items ORDER BY x;
CREATE VIEW by_group AS SELECT count(*) AS n FROM items GROUP BY x;
CREATE VIEW by_having AS SELECT id FROM items GROUP BY id HAVING max(x) > 1;
CREATE VIEW by_window AS SELECT id, row_number() OVER (PARTITION BY x) AS n FROM items;
CREATE VIEW by_named_window AS SELECT id, row_number() OVER w AS n FROM items WINDOW w AS (ORDER BY x);
CREATE VIEW by_distinct AS SELECT DISTINCT ON (x) id FROM items ORDER BY x;
CREATE VIEW by_union AS SELECT id FROM others UNION SELECT x FROM items;
CREATE VIEW by_exists AS SELECT id FROM others o WHERE EXISTS (SELECT 1 FROM items i WHERE i.x = o.id);
CREATE VIEW by_lateral AS SELECT o.id FROM others o, LATERAL (SELECT id FROM items i WHERE i.x = o.id) l;
CREATE VIEW by_cte AS WITH c AS (SELECT * FROM items) SELECT id FROM c;
CREATE VIEW by_derived AS SELECT d.id FROM (SELECT id, x AS y FROM items) d;
CREATE VIEW by_renamed AS SELECT r.b FROM items r (a, b, c);
CREATE VIEW by_qualified AS SELECT public.items.x FROM public.items;
CREATE VIEW by_filter AS SELECT count(*) FILTER (WHERE x > 1) AS n FROM items;
CREATE VIEW by_limit AS SELECT id FROM others LIMIT (SELECT max(x) FROM items);
CREATE VIEW by_case AS SELECT CASE WHEN x > 1 THEN id END AS id FROM items;
CREATE VIEW by_values AS SELECT id FROM others WHERE id IN (SELECT x FROM items);
CREATE VIEW by_aggregate_order AS SELECT array_agg(id ORDER BY x) AS ids FROM items;
CREATE VIEW keeps_using AS SELECT o.id FROM others o JOIN shared s USING (x);
CREATE VIEW keeps_plain AS SELECT i.id, i.kept, o.x FROM items i JOIN others o ON o.id = i.id;
CREATE VIEW keeps_count AS SELECT count(*) AS n FROM items;
CREATE VIEW keeps_alias AS SELECT kept AS x FROM items ORDER BY x;
CREATE VIEW keeps_row AS SELECT i AS whole FROM items i;
ALTER TABLE items DROP COLUMN x CASCADE;
```

```sql
SELECT * FROM by_on
-- inferred: None

SELECT * FROM by_using
-- inferred: None

SELECT * FROM by_natural
-- inferred: None

SELECT * FROM by_star
-- inferred: None

SELECT * FROM by_on_and_using
-- inferred: None

SELECT * FROM by_nested
-- inferred: None

SELECT * FROM by_renamed_using
-- inferred: None

SELECT * FROM by_view_using
-- inferred: None

SELECT * FROM by_function_using
-- inferred: None

SELECT * FROM keeps_renamed_using
-- inferred: tuple[int]

SELECT * FROM by_order
-- inferred: None

SELECT * FROM by_group
-- inferred: None

SELECT * FROM by_having
-- inferred: None

SELECT * FROM by_window
-- inferred: None

SELECT * FROM by_named_window
-- inferred: None

SELECT * FROM by_distinct
-- inferred: None

SELECT * FROM by_union
-- inferred: None

SELECT * FROM by_exists
-- inferred: None

SELECT * FROM by_lateral
-- inferred: None

SELECT * FROM by_cte
-- inferred: None

SELECT * FROM by_derived
-- inferred: None

SELECT * FROM by_renamed
-- inferred: None

SELECT * FROM by_qualified
-- inferred: None

SELECT * FROM by_filter
-- inferred: None

SELECT * FROM by_limit
-- inferred: None

SELECT * FROM by_case
-- inferred: None

SELECT * FROM by_values
-- inferred: None

SELECT * FROM by_aggregate_order
-- inferred: None

SELECT * FROM keeps_using
-- inferred: tuple[int]

SELECT * FROM keeps_plain
-- inferred: tuple[int, int | None, int | None]

SELECT * FROM keeps_count
-- inferred: tuple[int]

SELECT * FROM keeps_alias
-- inferred: tuple[int | None]

SELECT * FROM keeps_row
-- inferred: None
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
