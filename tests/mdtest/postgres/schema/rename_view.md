# Renamed views

## A view moves to its new name

Each way to rename a view keeps its columns, and a view over it keeps its own.

`schema.sql`:

```sql
CREATE TABLE t (id INTEGER NOT NULL, name TEXT);
CREATE VIEW v AS SELECT id, name FROM t;
CREATE VIEW over_v AS SELECT id FROM v;
ALTER VIEW v RENAME TO w;
CREATE VIEW first AS SELECT name FROM t;
ALTER TABLE first RENAME TO second;
ALTER VIEW IF EXISTS second RENAME TO third;
CREATE MATERIALIZED VIEW m AS SELECT id FROM t;
ALTER MATERIALIZED VIEW m RENAME TO n;
CREATE SCHEMA app;
CREATE VIEW app.v AS SELECT id FROM t;
ALTER VIEW app.v RENAME TO "W";
```

```sql
SELECT * FROM w
-- inferred: tuple[int, str | None]

SELECT * FROM over_v
-- inferred: tuple[int]

SELECT * FROM third
-- inferred: tuple[str | None]

SELECT * FROM n
-- inferred: tuple[int]

SELECT * FROM app."W"
-- inferred: tuple[int]

-- error: [unknown-table] "table `v` does not exist in the schema"
SELECT id FROM v
```

## A later change to the table

A view whose table lost a `NOT NULL` after the rename is nullable, and a new view can take the old
name.

`schema.sql`:

```sql
CREATE TABLE t (id INTEGER NOT NULL);
CREATE VIEW v AS SELECT id FROM t;
ALTER VIEW v RENAME TO w;
ALTER TABLE t ALTER COLUMN id DROP NOT NULL;
CREATE VIEW v AS SELECT 'x' AS id;
```

```sql
SELECT id FROM w
-- inferred: tuple[int | None]

SELECT id FROM v
-- inferred: tuple[typing.Literal['x']]
```

## In MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE t (id INTEGER NOT NULL);
CREATE VIEW v AS SELECT id FROM t;
RENAME TABLE v TO w;
CREATE VIEW v AS SELECT id FROM t;
ALTER TABLE v RENAME TO x;
```

```sql
SELECT id FROM w
-- inferred: tuple[int]

SELECT id FROM x
-- inferred: tuple[int]
```

## Comments, rules and triggers

They move with the view.

`schema.sql`:

```sql
CREATE TABLE src (id INT, n INT);
CREATE VIEW totals AS SELECT id, count(*) AS n FROM src GROUP BY id;
COMMENT ON COLUMN totals.n IS 'Rows per id';
CREATE TRIGGER t INSTEAD OF INSERT ON totals FOR EACH ROW EXECUTE FUNCTION f();
CREATE RULE r AS ON DELETE TO totals DO INSTEAD NOTHING;
ALTER VIEW totals RENAME TO counts;
```

```python
from sqlty import SQL

a = SQL("--sql\nINSERT INTO counts (id) VALUES ($1)")
b = SQL("--sql\nDELETE FROM counts WHERE id = 1")
# error: [rejected-query] "PostgreSQL cannot update view `counts`: it is not automatically updatable and has no `INSTEAD OF UPDATE` trigger"
c = SQL("--sql\nUPDATE counts SET id = 1 WHERE id = 2")
```

```python
q = "--sql\nSELECT id FROM counts WHERE <CURSOR>n = 1"
# hover: Column `n` of `counts`: `BIGINT NOT NULL`
# hover:
# hover: Rows per id
```
