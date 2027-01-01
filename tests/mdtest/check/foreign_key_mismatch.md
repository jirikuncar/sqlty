# foreign-key-mismatch

A column with a `FOREIGN KEY` may be compared (`=`, `<>`, `IN`, `USING`, in `ON`, `WHERE`,
`HAVING`) only with:

- the same column, of the same or another row (self-join, other alias),
- the column its foreign key references,
- a column holding the same keys: one referencing the same column, or reaching it
  through a chain of foreign keys, or
- a column of the same name that is no key by itself.

The columns of a composite foreign key match pairwise and together: each column with its
own referenced column, all of them against one row (one alias) of the referenced table. Once
one row holds the whole key, other rows may be compared with part of it.

```toml
[tool.sqlty.rules]
cross-join = "ignore"
stale-type = "ignore"
narrow-type = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE products (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    customer_id INTEGER NOT NULL REFERENCES customers (id),
    total INTEGER NOT NULL
);
CREATE TABLE vip (customer_id INTEGER PRIMARY KEY REFERENCES customers);
CREATE TABLE vip_notes (vip_id INTEGER NOT NULL REFERENCES vip (customer_id), note TEXT);
CREATE TABLE employees (id INTEGER PRIMARY KEY, manager_id INTEGER REFERENCES employees (id));

CREATE TABLE warehouses (region TEXT, code TEXT, PRIMARY KEY (region, code));
CREATE TABLE stock (
    region TEXT NOT NULL,
    code TEXT NOT NULL,
    product_id INTEGER NOT NULL REFERENCES products,
    FOREIGN KEY (region, code) REFERENCES warehouses (region, code)
);
CREATE TABLE shipments (
    id INTEGER PRIMARY KEY,
    from_region TEXT NOT NULL,
    from_code TEXT NOT NULL,
    to_region TEXT NOT NULL,
    to_code TEXT NOT NULL,
    FOREIGN KEY (from_region, from_code) REFERENCES warehouses (region, code),
    FOREIGN KEY (to_region, to_code) REFERENCES warehouses (region, code)
);
CREATE TABLE tagged_orders (
    id INTEGER PRIMARY KEY,
    customer_id INTEGER REFERENCES customers ON UPDATE CASCADE,
    product_id INTEGER REFERENCES products ON DELETE SET NULL,
    tags JSONB NOT NULL DEFAULT JSON_QUERY(jsonb '[1]', '$[*]' WITH WRAPPER)
);
```

## Single-column keys

The referenced column, either operand order; the same column of another row.

```python
from sqlty import SQL

v1 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN customers c ON c.id = o.customer_id")
v2 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN customers c ON o.customer_id = c.id")
v3 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o, customers c WHERE c.id = o.customer_id")
v4 = SQL[tuple[int]]("--sql\nSELECT a.id FROM orders a JOIN orders b ON a.customer_id = b.customer_id AND a.id <> b.id")
v5 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id IN (SELECT id FROM customers)")
v6 = SQL[tuple[int]]("--sql\nSELECT v.customer_id FROM vip v JOIN customers c ON c.id = v.customer_id")
v7 = SQL[tuple[int]]("--sql\nSELECT n.vip_id FROM vip_notes n JOIN vip v ON v.customer_id = n.vip_id")

# Self-reference: the manager's id, another employee's manager, and the row's own id.
v8 = SQL[tuple[int]]("--sql\nSELECT e.id FROM employees e JOIN employees m ON m.id = e.manager_id")
v9 = SQL[tuple[int]]("--sql\nSELECT e.id FROM employees e JOIN employees p ON p.manager_id = e.manager_id")
v10 = SQL[tuple[int]]("--sql\nSELECT e.id FROM employees e WHERE e.manager_id = e.id")

# Two foreign keys referencing the same column (siblings), or reaching it through a chain of foreign keys:
a = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN vip v ON v.customer_id = o.customer_id")
b = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN vip v USING (customer_id)")
c = SQL[tuple[int]]("--sql\nSELECT n.vip_id FROM vip_notes n JOIN customers c ON c.id = n.vip_id")
d = SQL[tuple[int]]("--sql\nSELECT n.vip_id FROM vip_notes n JOIN orders o ON o.customer_id = n.vip_id")

# Reported.
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v1 = SQL[tuple[str]]("--sql\nSELECT p.name FROM orders o JOIN products p ON p.id = o.customer_id")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v2 = SQL[tuple[str]]("--sql\nSELECT p.name FROM orders o JOIN products p ON o.customer_id = p.id")
# A table whose default needs a query rewrite keeps its foreign keys.
# error: [foreign-key-mismatch] "tagged_orders.customer_id references customers.id, not products.id"
tagged = SQL[tuple[str]]("--sql\nSELECT p.name FROM tagged_orders t JOIN products p ON p.id = t.customer_id")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not orders.id"
v3 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id <> o.id")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not orders.total"
v4 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id = o.total")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v5 = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o JOIN products p ON p.id IN (o.customer_id, 3)")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v6 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id IN (SELECT id FROM products)")
# error: [foreign-key-mismatch] "employees.manager_id references employees.id, not orders.id"
v7 = SQL[tuple[int]]("--sql\nSELECT 1 FROM employees e JOIN orders o ON o.id = e.manager_id")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v8 = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o JOIN products p ON NOT (o.customer_id = p.id)")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v9 = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o, products p WHERE o.total > 1 OR o.customer_id = p.id")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v10 = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o, products p WHERE NOT (o.customer_id IN (p.id, 3))")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v11 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN products p ON o.id = p.id GROUP BY o.id, o.customer_id, p.id HAVING o.customer_id = p.id")

# Both sides hold a foreign key: each side is judged, the first failing one is reported.
# error: [foreign-key-mismatch] "stock.product_id references products.id, not orders.customer_id"
v12 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s JOIN orders o ON s.product_id = o.customer_id")

# Each branch of an `OR` chain is judged on its own.
# error[102:122]: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v13 = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o, products p WHERE o.total = 1 OR o.total = 2 OR o.customer_id = p.id OR o.total = 3")

# A subquery of a condition is judged in its own scope, which sees the outer one.
v1 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE EXISTS (SELECT 1 FROM customers c WHERE c.id = o.customer_id)")
v2 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE EXISTS (SELECT 1 FROM customers c WHERE c.id IN (SELECT customer_id FROM orders))")

# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v3 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE EXISTS (SELECT 1 FROM products p WHERE p.id = o.customer_id)")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v4 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.id IN (SELECT o2.id FROM orders o2 JOIN products p ON p.id = o2.customer_id)")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v5 = SQL[tuple[int]]("--sql\nSELECT 1 WHERE EXISTS (WITH c AS (SELECT 1 FROM orders o JOIN products p ON p.id = o.customer_id) SELECT 1 FROM c)")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v6 = SQL[tuple[int]]("--sql\nSELECT 1 WHERE 1 IN (SELECT 2 UNION SELECT 1 FROM orders o JOIN products p ON p.id = o.customer_id)")
```

### A namesake that is no key

A column of the same name that is neither a key nor references one, as in a log or
audit table, holds the same keys. `USING` reads the nearest source before the
joined table that has the column.

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY);
CREATE TABLE products (id INTEGER PRIMARY KEY);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customers (id));
CREATE TABLE reviews (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES products (id));
CREATE TABLE events (id BIGINT, customer_id INTEGER, kind TEXT);
```

```python
from sqlty import SQL

v1 = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o JOIN events e ON e.customer_id = o.customer_id")
v2 = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o JOIN events e USING (customer_id)")
v3 = SQL[tuple[int]]("--sql\nWITH d AS (SELECT 1 AS customer_id) SELECT 1 FROM reviews r, d JOIN orders o USING (customer_id)")
v4 = SQL[tuple[int]]("--sql\nSELECT 1 FROM reviews r, (SELECT 1 AS customer_id) d JOIN orders o USING (customer_id)")

# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not events.id"
v5 = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o JOIN events e ON e.id = o.customer_id")
# error: [foreign-key-mismatch] "reviews.customer_id references products.id, not orders.customer_id"
v6 = SQL[tuple[int]]("--sql\nSELECT 1 FROM reviews r JOIN orders o USING (customer_id)")
```

### One column of a composite key

A tenant column that is only part of a key identifies no row, so a namesake of it holds the
same keys, as does a foreign key whose chain ends at one.

`schema.sql`:

```sql
CREATE TABLE orgs (id INT PRIMARY KEY);
CREATE TABLE plans (org_id INT PRIMARY KEY REFERENCES orgs (id), anchor INT);
CREATE TABLE usage (org_id INT, month INT, total INT NOT NULL, PRIMARY KEY (org_id, month));
CREATE TABLE seats (org_id INT, seat INT, UNIQUE (org_id, seat));
CREATE TABLE usage_notes (id INT PRIMARY KEY, org_id INT, month INT, FOREIGN KEY (org_id, month) REFERENCES usage (org_id, month));
CREATE TABLE accounts (org_id INT PRIMARY KEY);
CREATE TABLE codes (org_id INT, code INT, PRIMARY KEY (org_id, code), UNIQUE (org_id));
CREATE TABLE profiles (id INT PRIMARY KEY REFERENCES orgs (id));
CREATE TABLE tasks (org_id INT, id INT, PRIMARY KEY (org_id, id));
CREATE TABLE task_log (id INT, title TEXT);
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT u.total FROM usage u JOIN plans p ON p.org_id = u.org_id")
b = SQL[tuple[int]]("--sql\nSELECT u.total FROM usage u JOIN plans p USING (org_id)")
c = SQL[tuple[int]]("--sql\nSELECT 1 FROM seats s JOIN plans p ON p.org_id = s.org_id")
d = SQL[tuple[int]]("--sql\nSELECT 1 FROM usage_notes n JOIN plans p ON p.org_id = n.org_id")
e = SQL[tuple[int]]("--sql\nSELECT 1 FROM usage_notes n JOIN seats s ON s.org_id = n.org_id")
i = SQL[tuple[int]]("--sql\nSELECT 1 FROM profiles p JOIN task_log t ON t.id = p.id")

# Unique by itself, another name, or `id`, which names a row of its own table:
# error: [foreign-key-mismatch] "plans.org_id references orgs.id, not accounts.org_id"
f = SQL[tuple[int]]("--sql\nSELECT 1 FROM accounts a JOIN plans p ON p.org_id = a.org_id")
# error: [foreign-key-mismatch] "plans.org_id references orgs.id, not codes.org_id"
g = SQL[tuple[int]]("--sql\nSELECT 1 FROM codes c JOIN plans p ON p.org_id = c.org_id")
# error: [foreign-key-mismatch] "plans.org_id references orgs.id, not usage.month"
h = SQL[tuple[int]]("--sql\nSELECT u.total FROM usage u JOIN plans p ON p.org_id = u.month")
# error: [foreign-key-mismatch] "profiles.id references orgs.id, not tasks.id"
j = SQL[tuple[int]]("--sql\nSELECT 1 FROM profiles p JOIN tasks t ON t.id = p.id")
```

## Chains through every declared key

A `DEFERRABLE` or `NOT VALID` foreign key is a link of the chain as any other. Foreign keys
that reference each other in a cycle hold the same keys. A key referencing its own column is
no link.

`schema.sql`:

```sql
CREATE TABLE orgs (id INT PRIMARY KEY);
CREATE TABLE members (org_id INT REFERENCES orgs (id), user_id INT, PRIMARY KEY (org_id, user_id));
CREATE TABLE keys (id INT PRIMARY KEY, org_id INT NOT NULL REFERENCES orgs (id), UNIQUE (org_id, id));
CREATE TABLE key_limits (
    key_id INT PRIMARY KEY, org_id INT NOT NULL,
    FOREIGN KEY (org_id, key_id) REFERENCES keys (org_id, id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE key_audits (key_id INT, org_id INT);
ALTER TABLE key_audits ADD FOREIGN KEY (org_id, key_id) REFERENCES keys (org_id, id) NOT VALID;
CREATE TABLE folders (
    id INT PRIMARY KEY, org_id INT NOT NULL, parent_id INT, UNIQUE (org_id, id),
    FOREIGN KEY (org_id, parent_id) REFERENCES folders (org_id, id),
    FOREIGN KEY (org_id) REFERENCES orgs (id)
);
CREATE TABLE files (org_id INT, folder_id INT, FOREIGN KEY (org_id, folder_id) REFERENCES folders (org_id, id));
CREATE TABLE users (id INT PRIMARY KEY);
CREATE TABLE profiles (id INT PRIMARY KEY REFERENCES users (id));
ALTER TABLE users ADD FOREIGN KEY (id) REFERENCES profiles (id) DEFERRABLE INITIALLY DEFERRED;
CREATE TABLE posts (id INT PRIMARY KEY, author_id INT REFERENCES users (id));
CREATE TABLE photos (id INT PRIMARY KEY, owner_id INT REFERENCES profiles (id));
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT 1 FROM members m JOIN key_limits l ON l.org_id = m.org_id")
b = SQL[tuple[int]]("--sql\nSELECT 1 FROM orgs o JOIN key_limits l ON l.org_id = o.id")
c = SQL[tuple[int]]("--sql\nSELECT 1 FROM members m JOIN key_audits a ON a.org_id = m.org_id")
d = SQL[tuple[int]]("--sql\nSELECT 1 FROM posts p JOIN photos f ON f.owner_id = p.author_id")
g = SQL[tuple[int]]("--sql\nSELECT 1 FROM files f JOIN orgs o ON o.id = f.org_id")

# error: [foreign-key-mismatch] "key_limits.org_id references keys.org_id, not users.id"
e = SQL[tuple[int]]("--sql\nSELECT 1 FROM users u JOIN key_limits l ON l.org_id = u.id")
# error: [foreign-key-mismatch] "posts.author_id references users.id, not orgs.id"
f = SQL[tuple[int]]("--sql\nSELECT 1 FROM posts p JOIN orgs o ON o.id = p.author_id")
```

### A column in several keys

The chain follows the key with the fewest columns, and of two alike the one that is not
deferred: a tenant's own key leads to the tenant.

`schema.sql`:

```sql
CREATE TABLE orgs (id INT PRIMARY KEY);
CREATE TABLE projects (id INT PRIMARY KEY, org_id INT NOT NULL, default_env INT, UNIQUE (org_id, id));
CREATE TABLE envs (
    id INT PRIMARY KEY, org_id INT NOT NULL, project_id INT, UNIQUE (org_id, id),
    FOREIGN KEY (org_id, project_id) REFERENCES projects (org_id, id),
    FOREIGN KEY (org_id) REFERENCES orgs (id)
);
ALTER TABLE projects ADD FOREIGN KEY (org_id, default_env) REFERENCES envs (org_id, id) DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE projects ADD FOREIGN KEY (org_id) REFERENCES orgs (id);
CREATE TABLE logs (org_id INT, project_id INT, FOREIGN KEY (org_id, project_id) REFERENCES projects (org_id, id));
CREATE TABLE drafts (id INT PRIMARY KEY);
CREATE TABLE teams (
    id INT PRIMARY KEY,
    FOREIGN KEY (id) REFERENCES drafts (id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (id) REFERENCES orgs (id)
);
CREATE TABLE seats (team_id INT REFERENCES teams (id));
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT 1 FROM logs l JOIN orgs o ON o.id = l.org_id")
b = SQL[tuple[int]]("--sql\nSELECT 1 FROM seats s JOIN orgs o ON o.id = s.team_id")
```

## Composite keys

Every column with its own referenced column, of one row, in any order, with `AND` and any
other conditions; `USING`; the same key of another row.

```python
from sqlty import SQL

v1 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region AND w.code = s.code")
v2 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON s.code = w.code AND s.region = w.region AND s.product_id = 3")
v3 = SQL[tuple[str]]("--sql\nSELECT code FROM stock JOIN warehouses USING (region, code)")
v4 = SQL[tuple[str]]("--sql\nSELECT a.code FROM stock a JOIN stock b ON a.region = b.region AND a.code = b.code")
v5 = SQL[tuple[int]]("--sql\nSELECT s.id FROM shipments s JOIN warehouses w ON w.region = s.to_region AND w.code = s.to_code")
v6 = SQL[tuple[int]]("--sql\nSELECT s.id FROM shipments s, warehouses w WHERE (s.from_region, s.from_code) = (w.region, w.code)")
v7 = SQL[tuple[int]]("--sql\nSELECT s.id FROM shipments s WHERE (s.from_region, s.from_code) IN (SELECT region, code FROM warehouses)")

# An `OR` branch or `IN` list item is read with the terms `AND` joins it to:
v8 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region AND (w.code = s.code OR s.code IS NULL)")
v9 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON (w.region, w.code) = (s.region, s.code) WHERE s.region = w.region OR s.product_id = 2")

# A key with a column `IS NULL` references no row:
v10 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region AND s.code IS NULL")

# A key column and its referenced column equal to the same constant or parameter, as a tenant is:
v1 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.code AND w.region = $1 WHERE s.region = $1")
v2 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.code AND w.region = 'eu' AND 'eu' = s.region")

# A single-item `IN` list pins as `=` does:
v3 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.code AND w.region IN ('eu') AND s.region IN ('eu')")

# Equal through other columns, constants or parameters, as a tenant compared with a third table's is; `IS NOT DISTINCT FROM` reads as `=`, and a cast column as itself:
v1 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN stock t ON t.region = s.region JOIN warehouses w ON w.region = t.region AND w.code = s.code")
v2 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.code AND w.region = :r WHERE :r = s.region")
v3 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region IS NOT DISTINCT FROM s.region AND w.code = s.code")
v4 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region::text = s.region AND w.code = s.code::text")
v5 = SQL[tuple[str]]("--sql\nSELECT s.code FROM stock s WHERE s.code IN (SELECT w.code FROM warehouses w WHERE w.region = s.region)")
v6 = SQL[tuple[str]]("--sql\nSELECT s.code FROM stock s WHERE s.code IN (SELECT w.code FROM warehouses w WHERE w.region IS NOT DISTINCT FROM s.region)")
v7 = SQL[tuple[str]]("--sql\nSELECT s.code FROM stock s WHERE s.region = 'eu' AND s.code IN (SELECT code FROM warehouses WHERE 'eu' = region)")
v8 = SQL[tuple[str]]("--sql\nSELECT s.code FROM stock s WHERE EXISTS (SELECT w.*, w.code FROM warehouses w WHERE w.region = s.region)")

# A term read as no comparison that relates both rows may compare the rest of the key:
v9 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region AND lower(w.code) = lower(s.code)")
v10 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region AND COALESCE(w.code = s.code, false)")
v11 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON CASE WHEN s.code = w.code THEN w.region = s.region END")

# Columns swapped:
# error: [foreign-key-mismatch] "stock.region references warehouses.region, not warehouses.code"
# error: [foreign-key-mismatch] "stock.code references warehouses.code, not warehouses.region"
v1 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.region AND w.region = s.code")

# Pairs right, rows different:
# error: [foreign-key-mismatch] "stock (region, code) references one warehouses row, compared with a.region and b.code"
v2 = SQL[tuple[str]]("--sql\nSELECT a.code FROM stock s, warehouses a, warehouses b WHERE s.region = a.region AND s.code = b.code")

# Columns of two foreign keys mixed:
# error: [foreign-key-mismatch] "shipments (from_region, from_code) and (to_region, to_code) mixed: from_region = w.region, to_code = w.code"
v3 = SQL[tuple[int]]("--sql\nSELECT s.id FROM shipments s JOIN warehouses w ON w.region = s.from_region AND w.code = s.to_code")

# Only part of the key compared, the rest pinned on one side only:
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on region only"
v4 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region")
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on region only"
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on code only"
v5 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region OR w.code = s.code")
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on region only"
v6 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region AND w.code = $1")
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on region only"
v7 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region AND w.code IN (s.code, 'x')")
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on region only"
v8 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region AND w.code <> 'x' AND s.code <> 'x'")

# Pinned to different constants or parameters, or to `NULL`:
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on code only"
v9 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.code AND w.region = $1 WHERE s.region = $2")
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on code only"
v10 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.code AND w.region = 'eu' AND s.region = 'us'")
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on code only"
v11 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.code AND w.region = NULL AND s.region = NULL")

# A correlated subquery compares the rest of the key only when it selects it for `IN`:
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on region only"
v12 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s WHERE EXISTS (SELECT 1 FROM warehouses w WHERE w.region = s.region)")
```

### A self-referencing composite key

`schema.sql`:

```sql
CREATE TABLE nodes (tree INT, id INT, parent_id INT, PRIMARY KEY (tree, id), FOREIGN KEY (tree, parent_id) REFERENCES nodes (tree, id));
```

```python
from sqlty import SQL

v1 = SQL[tuple[int]]("--sql\nSELECT 1 FROM nodes n JOIN nodes p ON p.tree = n.tree AND p.id = n.parent_id")
v2 = SQL[tuple[int]]("--sql\nSELECT 1 FROM nodes n JOIN nodes p ON (p.tree, p.id) = (n.tree, n.parent_id)")

# error: [foreign-key-mismatch] "nodes (tree, parent_id) references nodes (tree, id), compared with p on parent_id only"
v3 = SQL[tuple[int]]("--sql\nSELECT 1 FROM nodes n JOIN nodes p ON p.id = n.parent_id")
```

## Keys sharing a tenant column

Every key of a multi-tenant schema starts with the tenant. `t.tenant_id = u.tenant_id`
compares that part of each key, and a complete key compared elsewhere ties the rows.

`schema.sql`:

```sql
CREATE TABLE users (tenant_id INTEGER, id INTEGER, PRIMARY KEY (tenant_id, id));
CREATE TABLE projects (
    tenant_id INTEGER, id INTEGER, owner_id INTEGER,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, owner_id) REFERENCES users (tenant_id, id)
);
CREATE TABLE tasks (
    tenant_id INTEGER, id INTEGER, project_id INTEGER, assignee_id INTEGER,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, project_id) REFERENCES projects (tenant_id, id),
    FOREIGN KEY (tenant_id, assignee_id) REFERENCES users (tenant_id, id)
);
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t JOIN projects p ON p.tenant_id = t.tenant_id AND p.id = t.project_id JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id")
b = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t JOIN projects p ON p.tenant_id = t.tenant_id AND p.id = t.project_id JOIN users u ON u.tenant_id = t.tenant_id AND u.id = p.owner_id")
c = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t WHERE t.assignee_id IN (SELECT u.id FROM users u WHERE u.tenant_id = t.tenant_id)")
d = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t WHERE t.tenant_id = $1 AND t.assignee_id IN (SELECT id FROM users WHERE tenant_id = $1)")
e = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t JOIN projects p ON p.tenant_id = t.tenant_id AND t.assignee_id = p.owner_id")

# The rest of the key against no row, or a `?` written twice, which binds two parameters:
# error: [foreign-key-mismatch] "tasks (tenant_id, assignee_id) references users (tenant_id, id), compared with u on assignee_id only"
a = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t JOIN users u ON u.id = t.assignee_id")
# error: [foreign-key-mismatch] "tasks (tenant_id, assignee_id) references users (tenant_id, id), compared with users on assignee_id only"
b = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t WHERE t.tenant_id = ? AND t.assignee_id IN (SELECT id FROM users WHERE tenant_id = ?)")
```

### Several rows of the referenced table

One row that holds the whole key is enough; the others may share the tenant only. Without
one, no row is the referenced one.

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id JOIN users v ON v.tenant_id = p.tenant_id AND v.id <> u.id")
b = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users v ON v.tenant_id = p.tenant_id JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id")
c = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id JOIN users v ON v.tenant_id = p.tenant_id AND v.id = p.owner_id")
d = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p LEFT JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id LEFT JOIN users v ON v.tenant_id = p.tenant_id AND v.id <> u.id")
e = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users v ON v.tenant_id = p.tenant_id LEFT JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id")
f = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p, users u, users v WHERE u.tenant_id = p.tenant_id AND v.id = p.owner_id AND v.tenant_id = u.tenant_id")
g = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id WHERE EXISTS (SELECT 1 FROM users v, users w WHERE v.tenant_id = p.tenant_id AND v.id = p.owner_id AND w.tenant_id = p.tenant_id)")

# No row holds the whole key:
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references one users row, compared with u.tenant_id and v.id"
h = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p, users u, users v WHERE u.tenant_id = p.tenant_id AND v.id = p.owner_id")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references one users row, compared with u.tenant_id and v.tenant_id"
i = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p, users u, users v WHERE u.tenant_id = p.tenant_id AND v.tenant_id = p.tenant_id")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with v on tenant_id only"
j = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id OR u.id = 1 JOIN users v ON v.tenant_id = p.tenant_id")
```

#### Two keys of one table

`schema.sql`:

```sql
CREATE TABLE accounts (tenant_id INT, id INT, PRIMARY KEY (tenant_id, id));
CREATE TABLE transfers (
    tenant_id INT, id INT, from_id INT, to_id INT,
    FOREIGN KEY (tenant_id, from_id) REFERENCES accounts (tenant_id, id),
    FOREIGN KEY (tenant_id, to_id) REFERENCES accounts (tenant_id, id)
);
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT 1 FROM transfers t JOIN accounts f ON f.tenant_id = t.tenant_id AND f.id = t.from_id JOIN accounts g ON g.tenant_id = t.tenant_id AND g.id = t.to_id")
b = SQL[tuple[int]]("--sql\nSELECT 1 FROM transfers t JOIN accounts f ON f.tenant_id = t.tenant_id AND f.id = t.from_id JOIN accounts g ON g.tenant_id = t.tenant_id AND g.id <> f.id")

# error: [foreign-key-mismatch] "transfers (tenant_id, to_id) references one accounts row, compared with f.tenant_id and g.id"
c = SQL[tuple[int]]("--sql\nSELECT 1 FROM transfers t JOIN accounts f ON f.tenant_id = t.tenant_id AND f.id = t.from_id JOIN accounts g ON g.id = t.to_id")
```

#### Every column in a key of its own

`schema.sql`:

```sql
CREATE TABLE orgs (id INT PRIMARY KEY);
CREATE TABLE users (id INT PRIMARY KEY, org_id INT REFERENCES orgs (id), UNIQUE (org_id, id));
CREATE TABLE tasks (
    id INT PRIMARY KEY, org_id INT REFERENCES orgs (id), owner_id INT REFERENCES users (id),
    FOREIGN KEY (org_id, owner_id) REFERENCES users (org_id, id)
);
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t, users u, users v WHERE u.org_id = t.org_id AND v.org_id = t.org_id")
# error: [foreign-key-mismatch] "tasks (org_id, owner_id) references one users row, compared with u.org_id and v.id"
b = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t, users u, users v WHERE u.org_id = t.org_id AND v.id = t.owner_id")
```

### An outer join's `ON`

It does not hold for the rows it leaves unmatched, so it counts only for the comparisons in
it and for those of a row it joins, which is `NULL` when unmatched.

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p LEFT JOIN users u ON u.id = p.owner_id AND u.tenant_id = $1 AND p.tenant_id = $1")
b = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p LEFT JOIN users u ON u.tenant_id = p.tenant_id WHERE u.id = p.owner_id")
c = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t LEFT JOIN projects p ON p.tenant_id = t.tenant_id AND p.id = t.project_id LEFT JOIN users u ON u.tenant_id = p.tenant_id AND u.id = t.assignee_id")
d = SQL[tuple[int]]("--sql\nSELECT t.id FROM tasks t LEFT JOIN projects p ON p.tenant_id = t.tenant_id AND p.id = t.project_id JOIN users u ON u.tenant_id = p.tenant_id AND u.id = t.assignee_id")
e = SQL[tuple[int]]("--sql\nSELECT p.id FROM users u RIGHT JOIN projects p ON u.tenant_id = p.tenant_id WHERE u.id = p.owner_id")
f = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p FULL JOIN users u ON u.tenant_id = p.tenant_id WHERE u.id = p.owner_id")

# Compared elsewhere, of rows the outer join keeps unmatched:
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
g = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p LEFT JOIN tasks t ON p.tenant_id = $1 JOIN users u ON u.id = p.owner_id AND u.tenant_id = $1")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
h = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON t.tenant_id = p.tenant_id AND u.tenant_id = p.tenant_id")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
i = SQL[tuple[int]]("--sql\nSELECT p.id FROM tasks t RIGHT JOIN projects p ON p.tenant_id = $1 JOIN users u ON u.id = p.owner_id AND u.tenant_id = $1")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
j = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p LEFT JOIN tasks t ON p.owner_id IS NULL JOIN users u ON u.tenant_id = $1 AND u.id = p.owner_id")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on tenant_id only"
k = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON true LEFT JOIN tasks t ON u.tenant_id = p.tenant_id LEFT JOIN tasks w ON u.id = p.owner_id")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
l = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks w ON w.id = 1 LEFT JOIN tasks t ON t.id = w.id AND u.tenant_id = p.tenant_id")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
m = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p FULL JOIN tasks t ON p.tenant_id = $1 JOIN users u ON u.id = p.owner_id AND u.tenant_id = $1")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on tenant_id only"
n = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.tenant_id = p.tenant_id LEFT JOIN tasks w USING (id) LEFT JOIN tasks t ON u.id = p.owner_id")

# A term that `NULL` fails proves the join matched:
o = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE t.id IS NOT NULL")
q = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE t.id BETWEEN 1 AND 9")
r1 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE NOT t.id = 1")
r2 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE NOT (t.id IS NULL OR t.id = 1)")
r3 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE (t.id > 1) IS TRUE")
r4 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE (t.id > 1) IS FALSE")
r5 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE t.id + 1 > 2")
r6 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE t.id = ANY (ARRAY[1, 2])")
r7 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE 5 BETWEEN t.id AND 9")
r8 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE t.id NOT IN (1, 2)")
r9 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE (t.id, t.tenant_id) IN ((1, 2))")
r10 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE abs(-t.id) = 1")
r11 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE (t.id = 1 OR t.id = 2) AND (p.id = 1 OR p.id = 2)")
r12 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE NOT (t.id > 1 AND t.tenant_id > 1) AND (p.id = 1 OR p.id = 2)")
r13 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE t.id IS DISTINCT FROM NULL")
r14 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE t.id IS NOT DISTINCT FROM 1")
r15 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE (t.id = 1) IS NOT UNKNOWN")
r16 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE t.id::text SIMILAR TO '1'")

# The row may be of a derived table, a CTE or a function:
v1 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN (SELECT id FROM tasks) s ON u.tenant_id = p.tenant_id WHERE s.id IS NOT NULL")
v2 = SQL[tuple[int]]("--sql\nWITH s AS (SELECT id FROM tasks) SELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN s ON u.tenant_id = p.tenant_id JOIN tasks w ON w.id = s.id")
v3 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN generate_series(1, 2) AS g(n) ON u.tenant_id = p.tenant_id WHERE g.n = 1")

# These pass for a row without a match:
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
s1 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE (t.id > 1) IS NOT TRUE")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
s2 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE NOT (t.id > 1 AND u.id > 1)")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
s3 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE coalesce(t.id, 1) = 1")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
s4 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE 5 NOT BETWEEN t.id AND 1")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
s5 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE (t.id = 1 OR p.id = 1) AND (p.id = 1 OR p.id = 2)")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
s6 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE string_to_array(t.id::text, ',')::int[] || ARRAY[1] = ARRAY[1]")
# error: [foreign-key-mismatch] "projects (tenant_id, owner_id) references users (tenant_id, id), compared with u on owner_id only"
s7 = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN tasks t ON u.tenant_id = p.tenant_id WHERE t.id IS NOT DISTINCT FROM NULL")
```

### Equalities of the enclosing query

A correlated subquery sees the equalities of the queries around it: the terms `AND` joins at
the top of their `WHERE`, `HAVING` and inner joins' `ON`. An outer join's `ON` does not hold
for a row the join finds no match for. A `LATERAL` subquery sees the `ON` terms of the inner
joins before it. At most 64 such terms count for one subquery.

```python
from sqlty import SQL

f = SQL[tuple[int, int]]("--sql\nSELECT p.id, (SELECT count(*)::int FROM tasks t WHERE t.tenant_id = u.tenant_id AND t.project_id = p.id) FROM projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id")
g = SQL[tuple[int, int]]("--sql\nSELECT p.id, (SELECT count(*)::int FROM tasks t WHERE t.tenant_id = $1 AND t.project_id = p.id) FROM projects p WHERE p.tenant_id = $1")
h = SQL[tuple[int]]("--sql\nSELECT p.id FROM projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id WHERE EXISTS (SELECT 1 FROM tasks t WHERE t.tenant_id = u.tenant_id AND t.project_id = p.id)")
i = SQL[tuple[int, int]]("--sql\nSELECT p.id, (SELECT (SELECT count(*)::int FROM tasks t WHERE t.tenant_id = u.tenant_id AND t.project_id = p.id)) FROM projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id")
j = SQL[tuple[int, int]]("--sql\nSELECT p.id, c.n FROM projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id, LATERAL (SELECT count(*)::int AS n FROM tasks t WHERE t.tenant_id = u.tenant_id AND t.project_id = p.id) c")
l = SQL[tuple[int, int]]("--sql\nSELECT p.id, (SELECT count(*)::int FROM tasks t WHERE t.tenant_id = $1 AND t.project_id = p.id) FROM projects p GROUP BY p.tenant_id, p.id HAVING p.tenant_id = $1")
r = SQL[tuple[int, int]]("--sql\nSELECT p.id, c.n FROM (projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id) CROSS JOIN LATERAL (SELECT count(*)::int AS n FROM tasks t WHERE t.tenant_id = u.tenant_id AND t.project_id = p.id) c")

# Pinned to different parameters, equal only in an `OR` branch or an outer join's `ON`, an alias the subquery reuses, or a `LATERAL` subquery before the `WHERE` term:
# error: [foreign-key-mismatch] "tasks (tenant_id, project_id) references projects (tenant_id, id), compared with p on project_id only"
m = SQL[tuple[int, int]]("--sql\nSELECT p.id, (SELECT count(*)::int FROM tasks t WHERE t.tenant_id = $1 AND t.project_id = p.id) FROM projects p WHERE p.tenant_id = $2")
# error: [foreign-key-mismatch] "tasks (tenant_id, project_id) references projects (tenant_id, id), compared with p on project_id only"
n = SQL[tuple[int, int]]("--sql\nSELECT p.id, (SELECT count(*)::int FROM tasks t WHERE t.tenant_id = u.tenant_id AND t.project_id = p.id) FROM projects p, users u WHERE (u.tenant_id = p.tenant_id AND u.id = p.owner_id) OR p.id = 1")
# error: [foreign-key-mismatch] "tasks (tenant_id, project_id) references projects (tenant_id, id), compared with p on project_id only"
k = SQL[tuple[int, int]]("--sql\nSELECT p.id, (SELECT count(*)::int FROM tasks t WHERE t.tenant_id = u.tenant_id AND t.project_id = p.id) FROM projects p LEFT JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id")
# error: [foreign-key-mismatch] "tasks (tenant_id, project_id) references projects (tenant_id, id), compared with p on project_id only"
s = SQL[tuple[int, int]]("--sql\nSELECT p.id, (SELECT count(*)::int FROM tasks t WHERE t.tenant_id = $1 AND t.project_id = p.id) FROM projects p LEFT JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id AND u.tenant_id = $1")
# error: [foreign-key-mismatch] "tasks (tenant_id, project_id) references projects (tenant_id, id), compared with p on project_id only"
o = SQL[tuple[int, int]]("--sql\nSELECT p.id, (SELECT count(*)::int FROM tasks t, users u WHERE t.tenant_id = u.tenant_id AND t.project_id = p.id) FROM projects p JOIN users u ON u.tenant_id = p.tenant_id AND u.id = p.owner_id")
# error: [foreign-key-mismatch] "tasks (tenant_id, project_id) references projects (tenant_id, id), compared with p on project_id only"
q = SQL[tuple[int, int]]("--sql\nSELECT p.id, c.n FROM projects p, users u, LATERAL (SELECT count(*)::int AS n FROM tasks t WHERE t.tenant_id = u.tenant_id AND t.project_id = p.id) c WHERE u.tenant_id = p.tenant_id AND u.id = p.owner_id")
```

## Tuples with `IN` and what is not judged

Row values pair up by position, in `IN` lists and in `IN` subqueries, `NOT IN` too.

```python
from sqlty import SQL

v1 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s WHERE (s.region, s.code) IN (SELECT region, code FROM warehouses)")
v2 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s WHERE (s.region, s.code) NOT IN (SELECT w.region, w.code FROM warehouses w)")
v3 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s JOIN warehouses w ON (s.region, s.code) IN ((w.region, w.code), ('eu', 'a'))")
v4 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s WHERE (s.region, s.code, s.product_id) IN (SELECT region, code, 1 FROM warehouses)")
v5 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE (o.customer_id, o.total) IN (SELECT id, 10 FROM customers)")
v6 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE (o.customer_id, o.id) IN (SELECT customer_id, id FROM orders)")
v7 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE (o.customer_id) IN (SELECT id FROM customers)")
v8 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s WHERE (s.region, s.code) IN (('eu', 'a'), ('us', 'b'))")
v9 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s, warehouses w WHERE (s.region, s.code) IN (SELECT w.region, w.code FROM products)")

# Siblings: both keys reference `warehouses (region, code)`.
v10 = SQL[tuple[int]]("--sql\nSELECT 1 FROM shipments s WHERE (s.from_region, s.from_code) IN (SELECT to_region, to_code FROM shipments)")

# Reported.
# error: [foreign-key-mismatch] "stock.region references warehouses.region, not warehouses.code"
# error: [foreign-key-mismatch] "stock.code references warehouses.code, not warehouses.region"
v1 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s WHERE (s.region, s.code) IN (SELECT code, region FROM warehouses)")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v2 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE (o.customer_id, o.total) IN (SELECT id, 10 FROM products)")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v3 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o, products p WHERE (o.id, o.customer_id) NOT IN ((1, p.id))")
# error: [foreign-key-mismatch] "stock (region, code) references one warehouses row, compared with a.region and b.code"
v4 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s, warehouses a, warehouses b WHERE (s.region, s.code) IN ((a.region, b.code))")
# error: [foreign-key-mismatch] "shipments (from_region, from_code) and (to_region, to_code) mixed: from_region = warehouses.region, to_code = warehouses.code"
v5 = SQL[tuple[int]]("--sql\nSELECT s.id FROM shipments s WHERE (s.from_region, s.to_code) IN (SELECT region, code FROM warehouses)")

# Only part of the key in the tuple:
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with warehouses on region only"
v6 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s WHERE (s.region, s.product_id) IN (SELECT region, 1 FROM warehouses)")

# Not judged: neither side has a foreign key, constants, parameters, CTEs and derived tables.
v1 = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o JOIN products p ON p.id = o.id")
v2 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id = 3")
v3 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id = :customer")
v4 = SQL[tuple[int]]("--sql\nWITH x AS (SELECT customer_id FROM orders) SELECT 1 FROM x JOIN products p ON p.id = x.customer_id")
v5 = SQL[tuple[int]]("--sql\nSELECT 1 FROM (SELECT customer_id FROM orders) o JOIN products p ON p.id = o.customer_id")
v6 = SQL[tuple[int]]("--sql\nSELECT s.id FROM shipments s WHERE s.from_region = 'eu'")
v7 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id IN (SELECT id FROM products UNION SELECT id FROM customers)")
# error: [rejected-query] "PostgreSQL rejects a subquery of 2 columns where 1 is expected"
v8 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id IN (SELECT * FROM products)")

# Neither are row values of different lengths, which the database rejects.
v9 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s, warehouses w WHERE (s.region, s.code) = (w.region)")
v10 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s, warehouses w WHERE (s.region, s.code) = (w.region, w.code, 1)")
# error: [rejected-query] "PostgreSQL rejects a subquery of 1 column where 2 are expected"
v11 = SQL[tuple[int]]("--sql\nSELECT 1 FROM stock s WHERE (s.region, s.code) IN (SELECT region FROM warehouses)")
```

## Tables defined later

A key may reference a table created further down: in a column, a table constraint,
`ALTER TABLE` or a cycle. Schema files kept in name order do so, and so do `mysqldump`
(behind `FOREIGN_KEY_CHECKS = 0`) and SQLite, which checks keys only when rows change.

`schema.sql`:

```sql
CREATE TABLE rotation_state (rotation_id INTEGER PRIMARY KEY, FOREIGN KEY (rotation_id) REFERENCES rotations (id));
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customers, product_id INTEGER);
ALTER TABLE orders ADD CONSTRAINT orders_product_id_fkey FOREIGN KEY (product_id) REFERENCES products (id);
CREATE TABLE customers (id INTEGER PRIMARY KEY, last_order_id INTEGER REFERENCES orders (id));
CREATE TABLE products (id INTEGER PRIMARY KEY);
CREATE TABLE rotations (id INTEGER PRIMARY KEY);
CREATE TABLE schedule_rules (id INTEGER PRIMARY KEY, rotation_id INTEGER REFERENCES rotations (id));
```

```python
from sqlty import SQL

v1 = SQL[tuple[int]]("--sql\nSELECT r.id FROM schedule_rules r JOIN rotation_state s ON s.rotation_id = r.rotation_id")
v2 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN customers c ON c.id = o.customer_id")
v3 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN products p ON p.id = o.product_id")
v4 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN customers c ON c.last_order_id = o.id")

# error: [foreign-key-mismatch] "rotation_state.rotation_id references rotations.id, not schedule_rules.id"
v5 = SQL[tuple[int]]("--sql\nSELECT r.id FROM schedule_rules r JOIN rotation_state s ON s.rotation_id = r.id")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
v6 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN products p ON p.id = o.customer_id")
# error: [foreign-key-mismatch] "orders.product_id references products.id, not customers.id"
v7 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN customers c ON c.id = o.product_id")
# error: [foreign-key-mismatch] "customers.last_order_id references orders.id, not products.id"
v8 = SQL[tuple[int]]("--sql\nSELECT c.id FROM customers c JOIN products p ON p.id = c.last_order_id")
```

### MySQL: a dump in name order

`schema.sql`:

```sql
SET FOREIGN_KEY_CHECKS = 0;
CREATE TABLE orders (id INT PRIMARY KEY, customer_id INT, FOREIGN KEY (customer_id) REFERENCES customers (id)) ENGINE = InnoDB;
CREATE TABLE customers (id INT PRIMARY KEY) ENGINE = InnoDB;
CREATE TABLE products (id INT PRIMARY KEY) ENGINE = InnoDB;
SET FOREIGN_KEY_CHECKS = 1;
```

```toml
[tool.sqlty]
dialect = "mysql"

```

```python
from sqlty import SQL

a = SQL[tuple[int]]("-- sql\nSELECT o.id FROM orders o JOIN customers c ON c.id = o.customer_id")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
b = SQL[tuple[int]]("-- sql\nSELECT o.id FROM orders o JOIN products p ON p.id = o.customer_id")
```

## Renamed tables and columns

A key whose referenced table or column was renamed is not judged: the catalog
keeps the old name.

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY);
CREATE TABLE products (id INTEGER PRIMARY KEY);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customers (id), product_id INTEGER REFERENCES products (id));
ALTER TABLE customers RENAME COLUMN id TO cid;
ALTER TABLE products RENAME TO items;
```

```python
from sqlty import SQL

# error:
a = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o JOIN customers c ON c.cid = o.customer_id")
b = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o JOIN items i ON i.id = o.product_id")
```

### Referencing columns dropped, added or renamed

A dropped column takes its keys along, a renamed one keeps them, and
`ADD COLUMN ... REFERENCES` declares one.

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY);
CREATE TABLE products (id INTEGER PRIMARY KEY);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customers (id), buyer INTEGER REFERENCES customers (id));
ALTER TABLE orders DROP COLUMN customer_id;
ALTER TABLE orders ADD COLUMN customer_id INTEGER REFERENCES products (id);
ALTER TABLE orders RENAME COLUMN buyer TO buyer_id;
ALTER TABLE orders ADD COLUMN gone_id INTEGER REFERENCES missing (id);
```

```python
from sqlty import SQL

v1 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN products p ON p.id = o.customer_id")
v2 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN customers c ON c.id = o.buyer_id")
v3 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN products p ON p.id = o.gone_id")

# error: [foreign-key-mismatch] "orders.customer_id references products.id, not customers.id"
v4 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN customers c ON c.id = o.customer_id")
# error: [foreign-key-mismatch] "orders.buyer_id references customers.id, not products.id"
v5 = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN products p ON p.id = o.buyer_id")
```

## Dialects

Foreign keys come from the catalog, so every way a dialect declares one counts.

### PostgreSQL: `ALTER TABLE`, quoted names, `NOT VALID`

`schema.sql`:

```sql
CREATE TABLE "Customers" (id INTEGER PRIMARY KEY);
CREATE TABLE products (id INTEGER PRIMARY KEY);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER, product_id INTEGER);
ALTER TABLE orders ADD CONSTRAINT orders_customer FOREIGN KEY (customer_id) REFERENCES "Customers" (id);
ALTER TABLE orders ADD CONSTRAINT orders_product FOREIGN KEY (product_id) REFERENCES products (id) NOT VALID;
```

A `NOT VALID` key is still declared and meant to hold, so it is judged too.

```python
from sqlty import SQL

# error: [foreign-key-mismatch] "orders.customer_id references Customers.id, not products.id"
a = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN products p ON p.id = o.customer_id")
# error: [foreign-key-mismatch] "orders.product_id references products.id, not Customers.id"
b = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN \"Customers\" c ON c.id = o.product_id")
```

### SQLite: `REFERENCES` without a column

The primary key of the referenced table, composite included.

`schema.sql`:

```sql
CREATE TABLE warehouses (region TEXT, code TEXT, PRIMARY KEY (region, code));
CREATE TABLE stock (region TEXT, code TEXT, FOREIGN KEY (region, code) REFERENCES warehouses);
```

```toml
[tool.sqlty]
dialect = "sqlite"

```

```python
from sqlty import SQL

# error: [foreign-key-mismatch] "stock.region references warehouses.region, not warehouses.code"
# error: [foreign-key-mismatch] "stock.code references warehouses.code, not warehouses.region"
v1 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.region AND w.region = s.code")

# An empty `IN` list, which SQLite accepts, leaves the other terms judged:
# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on region only"
v2 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.region WHERE s.rowid IN ()")
```

#### Key declared out of column order

The columns of the key pair in the order the primary key lists them, not the order of
the table's columns.

`schema.sql`:

```sql
CREATE TABLE warehouses (region TEXT, code TEXT, PRIMARY KEY (code, region));
CREATE TABLE stock (code TEXT, region TEXT, FOREIGN KEY (code, region) REFERENCES warehouses);
```

```python
from sqlty import SQL

v1 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.code = s.code AND w.region = s.region")

# error: [foreign-key-mismatch] "stock.code references warehouses.code, not warehouses.region"
# error: [foreign-key-mismatch] "stock.region references warehouses.region, not warehouses.code"
v2 = SQL[tuple[str]]("--sql\nSELECT w.code FROM stock s JOIN warehouses w ON w.region = s.code AND w.code = s.region")
```

### An outer alias a subquery reuses

The message names it as the query does.

`schema.sql`:

```sql
CREATE TABLE p (x INT, y INT, z INT, PRIMARY KEY (x, y));
CREATE TABLE g (id INT PRIMARY KEY, a INT, b INT, FOREIGN KEY (a, b) REFERENCES p (x, y));
CREATE TABLE w (k INT);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

```python
from sqlty import SQL

# error: [foreign-key-mismatch] "g (a, b) references one p row, compared with q.x and p.y"
a = SQL[tuple[int]]("--sql\nSELECT 1 FROM p WHERE EXISTS (SELECT 1 FROM g JOIN p q(qx, qy, qz) ON g.a = q.qx CROSS JOIN w p WHERE g.b = y)")
```

### MySQL: only InnoDB keys

MySQL parses and ignores the foreign keys of other engines.

`schema.sql`:

```sql
CREATE TABLE customers (id INT PRIMARY KEY) ENGINE = InnoDB;
CREATE TABLE products (id INT PRIMARY KEY) ENGINE = InnoDB;
CREATE TABLE orders (id INT PRIMARY KEY, customer_id INT, FOREIGN KEY (customer_id) REFERENCES customers (id)) ENGINE = InnoDB;
CREATE TABLE archive (id INT PRIMARY KEY, customer_id INT, FOREIGN KEY (customer_id) REFERENCES customers (id)) ENGINE = MyISAM;
```

```toml
[tool.sqlty]
dialect = "mysql"

```

```python
from sqlty import SQL

# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
a = SQL[tuple[int]]("-- sql\nSELECT o.id FROM orders o JOIN products p ON p.id = o.customer_id")
# error:
b = SQL[tuple[int]]("-- sql\nSELECT a.id FROM archive a JOIN products p ON p.id = a.customer_id")
```
