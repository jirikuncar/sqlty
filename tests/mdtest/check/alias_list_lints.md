# Lints through an alias list

An alias list renames the columns of a table, not the table: the lints about the
table still see it.

## Tenant scope

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.tenancy]
table = "orgs"
```

`schema.sql`:

```sql
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
```

```python
from sqlty import SQL

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
names = SQL[tuple[str]]("--sql\nSELECT n FROM projects AS p(i, o, n)")

mine = SQL[tuple[str]]("--sql\nSELECT n FROM projects AS p(i, o, n) WHERE o = %s")
```

## Deprecated column

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.deprecated-columns]
"users.legacy_email" = { use = "email" }
```

`schema.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, legacy_email TEXT);
```

```python
from sqlty import SQL

# error: [deprecated-column] "`users.legacy_email` is deprecated: read `email` instead"
emails = SQL[tuple[str | None]]("--sql\nSELECT old FROM users AS u(i, e, old)")
```

## Foreign key mismatch

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE products (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers);
```

```python
from sqlty import SQL

# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
query = SQL[tuple[str, int]]("--sql\nSELECT p.name, o.id FROM orders AS o(id, buyer) JOIN products p ON p.id = o.buyer")
```

## Fanout aggregate

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE orders (id INTEGER PRIMARY KEY, total NUMERIC NOT NULL);
CREATE TABLE order_items (id INTEGER PRIMARY KEY, order_id INTEGER NOT NULL REFERENCES orders, amount NUMERIC NOT NULL);
```

```python
import decimal

from sqlty import SQL

# error: [fanout-aggregate] "AVG(o.t) aggregates orders, whose rows repeat once per order_items row"
query = SQL[tuple[decimal.Decimal | None]]("--sql\nSELECT AVG(o.t) FROM orders AS o(oid, t) JOIN order_items i ON i.order_id = o.oid")

# error: [fanout-aggregate] "AVG(x.t) aggregates x, whose rows repeat once per order_items row"
cte = SQL[tuple[decimal.Decimal | None]]("--sql\nWITH r AS (SELECT id, total FROM orders) SELECT AVG(x.t) FROM r AS x(oid, t) JOIN order_items i ON i.order_id = x.oid")
```
