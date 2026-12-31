# Corpus: LATERAL and arrays

A LATERAL subquery can read earlier FROM items; `CROSS JOIN LATERAL` and `JOIN LATERAL`
keep its nullability and `LEFT JOIN LATERAL` null-extends it. Array elements can be NULL
whatever the array's own constraint.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE items (id INTEGER PRIMARY KEY, val INTEGER NOT NULL);
CREATE TABLE parent_table (id INTEGER PRIMARY KEY);
CREATE TABLE child_table (parent_id INTEGER REFERENCES parent_table(id), status BOOLEAN NOT NULL);
CREATE TABLE customer (id INTEGER PRIMARY KEY, name TEXT NOT NULL, nickname TEXT);
CREATE TABLE invoice (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL);
CREATE TABLE users (id BIGINT PRIMARY KEY, admin BOOLEAN NOT NULL);
```

## Lateral items after an outer join

```sql
-- A LATERAL item reads the nullable side of the join as nullable, a name of its own as declared.
SELECT outer_side.name AS outer_name, kept_side.name AS kept_name, own.name AS own_name, element
FROM users u
LEFT JOIN customer c ON c.id = u.id,
LATERAL (SELECT c.name, u.admin) outer_side,
LATERAL (SELECT u.admin AS name) kept_side,
LATERAL (SELECT c.name FROM customer c) own,
LATERAL (SELECT n FROM unnest(ARRAY[c.name]) AS n) elements(element)
-- inferred: tuple[str | None, bool, str, str | None]
```

## Lateral joins and unnest

```sql
-- The cross-joined subquery keeps its NOT NULL column, while the left-joined one finds no row
-- for the largest id.
SELECT t.id, sub.result, nxt.next_id
FROM items t
CROSS JOIN LATERAL (SELECT t.val AS result FROM items LIMIT 1) sub
LEFT JOIN LATERAL (
    SELECT i.id AS next_id FROM items i WHERE i.id > t.id ORDER BY i.id LIMIT 1
) nxt ON true
-- inferred: tuple[int, int, int | None]

-- The null-extended row has NULL in every column, including the built object.
SELECT parent_table.id, latest_child.status AS latest_status, latest_child.snapshot::text AS snapshot
FROM parent_table
LEFT JOIN LATERAL (
    SELECT child_table.status, jsonb_build_object('status', child_table.status) AS snapshot
    FROM child_table
    WHERE child_table.parent_id = parent_table.id
) latest_child ON TRUE
-- inferred: tuple[int, bool | None, str | None]

-- An inner lateral join adds no NULLs, so the object is non-null and `nickname` keeps its own
-- nullability.
SELECT inv.id, cust_json.snapshot::text AS snapshot, cust_json.nickname
FROM invoice inv
JOIN LATERAL (
    SELECT jsonb_build_object('name', c.name) AS snapshot, c.nickname
    FROM customer c
    WHERE c.id = inv.customer_id
) cust_json ON TRUE
-- inferred: tuple[int, str, str | None]

-- An array can hold NULL elements, and a multi-argument `unnest` pads the shorter array with
-- NULLs.
SELECT * FROM unnest($1::BIGINT[], $2::BOOLEAN[]) AS t(user_id, admin)
-- inferred: tuple[int | None, bool | None]
```
