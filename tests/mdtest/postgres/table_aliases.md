# PostgreSQL table aliases

A table alias needs `AS` only when it is one of the words PostgreSQL reserves.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE orders (id integer PRIMARY KEY, name text);
CREATE TABLE items (id integer PRIMARY KEY, order_id integer NOT NULL, note text);
```

## Words other databases reserve

```sql
SELECT settings.id FROM orders o JOIN items settings ON settings.order_id = o.id
-- inferred: tuple[int]

SELECT format.id, pivot.name FROM items format LEFT JOIN orders pivot ON pivot.id = format.order_id
-- inferred: tuple[int, str | None]

SELECT global.id FROM items global, orders prewhere WHERE global.order_id = prewhere.id
-- inferred: tuple[int]

SELECT anti.id FROM orders anti JOIN items semi USING (id) CROSS JOIN items asof
-- inferred: tuple[int]

SELECT connect.id FROM orders connect ORDER BY connect.id
-- inferred: tuple[int]

SELECT qualify.note FROM (SELECT note FROM items) qualify
-- inferred: tuple[str | None]

SELECT match_recognize.id FROM orders match_recognize LIMIT 1
-- inferred: tuple[int]

UPDATE items settings SET note = 'x' FROM orders format WHERE format.id = settings.order_id RETURNING settings.id
-- inferred: tuple[int]

DELETE FROM items pivot USING orders start WHERE start.id = pivot.order_id RETURNING pivot.id
-- inferred: tuple[int]
```

## Words PostgreSQL reserves

They still end the table they follow.

```sql
SELECT o.id FROM orders o LEFT JOIN items ON items.order_id = o.id WHERE o.id = 1 FOR UPDATE OF o
-- inferred: tuple[int]

SELECT id FROM orders UNION SELECT id FROM items ORDER BY 1 OFFSET 1
-- inferred: tuple[int]

UPDATE orders SET name = 'x' RETURNING id
-- inferred: tuple[int]
```
