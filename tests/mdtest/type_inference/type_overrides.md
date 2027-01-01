# Type overrides

`[tool.sqlty.types]` sets the Python type a converter above the driver gives a SQL
type or a column.

## By SQL type

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
DATE = "datetime.date"
BOOLEAN = "bool"
NUMERIC = "decimal.Decimal"
```

`schema.sql`:

```sql
CREATE TABLE events (
    day DATE NOT NULL,
    done BOOLEAN,
    price DECIMAL(10, 2) NOT NULL,
    note TEXT NOT NULL
);
```

The override applies to schema columns,

```sql
SELECT day, done, price, note FROM events
-- columns: day: datetime.date (DATE)
-- columns: done: bool | None (BOOLEAN)
-- columns: price: decimal.Decimal (DECIMAL(10, 2))
-- columns: note: str (TEXT)

-- to casts,
SELECT CAST(note AS DATE) AS d FROM events
-- columns: d: datetime.date (DATE)

-- to expressions that return the column's values,
SELECT MAX(day) AS last FROM events
-- columns: last: datetime.date | None (DATE)

-- and not to expressions of another type.
SELECT day || '' AS text FROM events
-- columns: text: str (TEXT)
```

## Arrays of a SQLite ORM

An ORM that stores a SQLite list column as JSON text decodes it to a `list`. With
`ARRAY = "list"` its elements get the type of the spelling, with the elements'
own overrides; any other type is used as written.

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
ARRAY = "list"
DATE = "datetime.date"
NUMERIC = "decimal.Decimal"
```

`schema.sql`:

```sql
CREATE TABLE t (a ARRAY, b INT[] NOT NULL, c INTEGER ARRAY, d ARRAY_DATE, e ARRAY_NUMERIC);
```

```sql
SELECT * FROM t
-- columns: a: list[typing.Any] | None (ARRAY<ANY>)
-- columns: b: list[int] (ARRAY<INT>)
-- columns: c: list[int] | None (ARRAY<INT>)
-- columns: d: list[datetime.date] | None (ARRAY<DATE>)
-- columns: e: list[decimal.Decimal] | None (ARRAY<DECIMAL>)
```

## Arrays as another type

Any other type for `ARRAY` is used as written, whatever the elements.

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
ARRAY = "str"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT[] NOT NULL, b ARRAY_DATE);
```

```sql
SELECT * FROM t
-- columns: a: str (ARRAY<INT>)
-- columns: b: str | None (ARRAY<DATE>)
```

## By column

A key with a dot is `table.column`.

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
"events.duration" = "datetime.timedelta"
```

`schema.sql`:

```sql
CREATE TABLE events (duration INTEGER NOT NULL, other INTEGER NOT NULL);
```

```sql
SELECT duration, other FROM events
-- columns: duration: datetime.timedelta (INT)
-- columns: other: int (INT)
```

```python
import datetime

from sqlty import SQL

# error: [narrow-type] "SQL[tuple[int, int]] should be SQL[tuple[datetime.timedelta, int]]"
q = SQL[tuple[int, int]]("--sql\nSELECT duration, other FROM events")
```

## Foreign keys take the type of the column they reference

Through any number of foreign keys and column by column for a composite one. A column's own
entry wins, then the nearest one; a cycle and a foreign key to a column without an entry change
nothing.

```toml
[tool.sqlty.types]
"customers.id" = "app.ids.CustomerId"
"regions.code" = "app.ids.RegionCode"
"legacy.customer_id" = "str"
```

`schema.sql`:

```sql
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    customer_id INTEGER NOT NULL REFERENCES customers,
    referrer_id INTEGER REFERENCES vip (customer_id),
    parent_id INTEGER REFERENCES orders
);
CREATE TABLE customers (id INTEGER PRIMARY KEY);
CREATE TABLE vip (customer_id INTEGER PRIMARY KEY REFERENCES customers (id));
CREATE TABLE legacy (customer_id INTEGER PRIMARY KEY REFERENCES customers);
CREATE TABLE archive (customer_id INTEGER NOT NULL REFERENCES legacy);
CREATE TABLE regions (country INTEGER, code TEXT, PRIMARY KEY (country, code));
CREATE TABLE shops (
    country INTEGER NOT NULL,
    region TEXT NOT NULL,
    FOREIGN KEY (country, region) REFERENCES regions (country, code)
);
CREATE VIEW buyers AS SELECT customer_id AS buyer FROM orders;
CREATE TABLE gifts (customer_id INTEGER NOT NULL);
CREATE VIEW gifted AS SELECT customer_id FROM gifts;
ALTER TABLE gifts ADD FOREIGN KEY (customer_id) REFERENCES customers;
CREATE TABLE a (id INTEGER PRIMARY KEY);
CREATE TABLE b (id INTEGER PRIMARY KEY REFERENCES a);
ALTER TABLE a ADD FOREIGN KEY (id) REFERENCES b;
```

```sql
SELECT id, customer_id, referrer_id, parent_id FROM orders
-- columns: id: int (INT)
-- columns: customer_id: app.ids.CustomerId (INT)
-- columns: referrer_id: app.ids.CustomerId | None (INT)
-- columns: parent_id: int | None (INT)

SELECT l.customer_id, a.customer_id AS archived FROM legacy l JOIN archive a USING (customer_id)
-- columns: customer_id: str (INT)
-- columns: archived: str (INT)

SELECT country, region FROM shops
-- columns: country: int (INT)
-- columns: region: app.ids.RegionCode (TEXT)

SELECT buyer, MAX(buyer) AS last, COUNT(buyer) AS n FROM buyers GROUP BY buyer
-- columns: buyer: app.ids.CustomerId (INT)
-- columns: last: app.ids.CustomerId (INT)
-- columns: n: int (BIGINT)

SELECT gifted.customer_id, a.id FROM gifted JOIN a ON true
-- columns: customer_id: app.ids.CustomerId (INT)
-- columns: id: int (INT)
```

## A mapped foreign key types the column it references

The referenced column's other foreign keys follow. Where two entries reach a column, the first
in the configuration wins; an entry on the referenced column comes before both. A primary key
that references another table's, such as `employees.id`, keeps its type to itself. A column
without a foreign key takes the same type through an entry of its own.

```toml
[tool.sqlty.types]
"orders.customer_id" = "app.ids.CustomerId"
"events.customer_ref" = "app.ids.CustomerId"
"tasks.team_slug" = "app.ids.TeamSlug"
"shops.region" = "app.ids.RegionCode"
"refunds.account_id" = "app.ids.RefundedId"
"payments.account_id" = "app.ids.PaidId"
"sales.store_id" = "app.ids.SaleStoreId"
"stores.id" = "app.ids.StoreId"
"employees.id" = "app.ids.EmployeeId"
"public.employees.id" = "app.ids.LaterId"
```

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY);
CREATE TABLE orders (customer_id INTEGER NOT NULL REFERENCES customers);
CREATE TABLE invoices (customer_id INTEGER NOT NULL REFERENCES customers);
CREATE TABLE events (customer_ref INTEGER NOT NULL);
CREATE VIEW buyers AS SELECT id AS buyer FROM customers;

CREATE TABLE teams (slug TEXT PRIMARY KEY);
CREATE TABLE projects (id INTEGER PRIMARY KEY, team_slug TEXT NOT NULL UNIQUE REFERENCES teams);
CREATE TABLE tasks (team_slug TEXT NOT NULL REFERENCES projects (team_slug));

CREATE TABLE regions (country INTEGER, code TEXT, PRIMARY KEY (country, code));
CREATE TABLE shops (
    country INTEGER NOT NULL,
    region TEXT NOT NULL,
    PRIMARY KEY (country, region),
    FOREIGN KEY (country, region) REFERENCES regions (country, code)
);

CREATE TABLE accounts (id INTEGER PRIMARY KEY);
CREATE TABLE payments (account_id INTEGER NOT NULL REFERENCES accounts);
CREATE TABLE refunds (account_id INTEGER NOT NULL REFERENCES accounts);
CREATE TABLE ledgers (account_id INTEGER NOT NULL REFERENCES accounts);

CREATE TABLE stores (id INTEGER PRIMARY KEY);
CREATE TABLE sales (store_id INTEGER NOT NULL REFERENCES stores);
CREATE TABLE returns (store_id INTEGER NOT NULL REFERENCES stores);

CREATE TABLE persons (id INTEGER PRIMARY KEY);
CREATE TABLE employees (id INTEGER PRIMARY KEY REFERENCES persons);
CREATE TABLE badges (employee_id INTEGER NOT NULL REFERENCES employees);
```

```sql
SELECT c.id, i.customer_id, b.buyer, e.customer_ref
FROM customers c, invoices i, buyers b, events e
-- columns: id: app.ids.CustomerId (INT)
-- columns: customer_id: app.ids.CustomerId (INT)
-- columns: buyer: app.ids.CustomerId (INT)
-- columns: customer_ref: app.ids.CustomerId (INT)

SELECT p.id, p.team_slug, t.slug FROM projects p, teams t
-- columns: id: int (INT)
-- columns: team_slug: app.ids.TeamSlug (TEXT)
-- columns: slug: app.ids.TeamSlug (TEXT)

SELECT country, code FROM regions
-- columns: country: int (INT)
-- columns: code: app.ids.RegionCode (TEXT)

SELECT a.id, p.account_id AS paid, l.account_id AS ledger FROM accounts a, payments p, ledgers l
-- columns: id: app.ids.RefundedId (INT)
-- columns: paid: app.ids.PaidId (INT)
-- columns: ledger: app.ids.RefundedId (INT)

SELECT s.id, r.store_id, a.store_id AS sold FROM stores s, returns r, sales a
-- columns: id: app.ids.StoreId (INT)
-- columns: store_id: app.ids.StoreId (INT)
-- columns: sold: app.ids.SaleStoreId (INT)

SELECT p.id, b.employee_id FROM persons p, badges b
-- columns: id: int (INT)
-- columns: employee_id: app.ids.EmployeeId (INT)
```

## A CHECK constraint no longer narrows

```toml
[tool.sqlty.types]
"orders.status" = "app.Status"
```

`schema.sql`:

```sql
CREATE TABLE orders (status TEXT NOT NULL CHECK (status IN ('new', 'paid')));
```

```sql
SELECT status FROM orders
-- columns: status: app.Status (TEXT)
```

## Rewriting imports the type's module

`rewrite` and `check --fix` import the module a Python type names, as they import
`datetime` for a date.

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
DATE = "datetime.date"
"events.status" = "app.models.Status"
```

`schema.sql`:

```sql
CREATE TABLE events (day DATE NOT NULL, status TEXT NOT NULL);
```

```python
q = "--sql\nSELECT day, status FROM events"
# rewritten-file: import datetime
# rewritten-file: import app.models
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[datetime.date, app.models.Status]]("--sql\nSELECT day, status FROM events")
```

## Expressions of an overridden type

An expression takes the type set for its SQL type, as a column does. An array expression
takes `ARRAY`'s type, or is a list of its elements' type.

```toml
[tool.sqlty.types]
NUMERIC = "float"
```

`schema.sql`:

```sql
CREATE TABLE prices (amount numeric NOT NULL);
```

```sql
SELECT amount + 1 AS next, array_agg(amount) AS amounts, ARRAY[1] AS ints FROM prices
-- columns: next: float (DECIMAL)
-- columns: amounts: list[float] | None (ARRAY<DECIMAL>)
-- columns: ints: list[int] (ARRAY<INT>)
```

### An array expression in SQLite

Any `ARRAY` type but `list` is used as written; without one, an array is the text sqlite3 returns.

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
ARRAY = "bytes"
DATE = "datetime.date"
```

`schema.sql`:

```sql
CREATE TABLE t (d ARRAY_DATE NOT NULL);
```

```sql
SELECT coalesce(d, d) AS d FROM t
-- columns: d: bytes (ARRAY<DATE>)
```

### An array expression in SQLite without `ARRAY`

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
DATE = "datetime.date"
```

`schema.sql`:

```sql
CREATE TABLE t (d ARRAY_DATE NOT NULL);
```

```sql
SELECT coalesce(d, d) AS d FROM t
-- columns: d: str (ARRAY<DATE>)
```

## An override does not change how SQL combines types

A column an override renames still joins other columns by its SQL type. `sqlite3` converts a
value only where the result has a declared type, so an integer beside a `BOOLEAN` is an `int`.

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
BOOLEAN = "bool"
```

`schema.sql`:

```sql
CREATE TABLE t (n INTEGER NOT NULL, done BOOLEAN NOT NULL);
```

```sql
SELECT done AS x FROM t UNION SELECT n FROM t
-- columns: x: int (INT)

SELECT n AS x FROM t UNION SELECT done FROM t
-- columns: x: int (INT)

SELECT CASE WHEN done THEN n ELSE done END AS x FROM t
-- columns: x: int (INT)

SELECT coalesce(nullif(n, 0), done) AS x FROM t
-- columns: x: int (INT)

SELECT max(n, done) AS x FROM t
-- columns: x: int (INT)

SELECT CASE WHEN n > 1 THEN n ELSE done END AS x FROM t UNION SELECT 1.5
-- columns: x: float (DOUBLE)
```

### In MySQL

Converting bytes to text can fail, whatever Python type the column has.

```toml
[tool.sqlty]
dialect = "mysql"

[tool.sqlty.types]
"BIT(3)" = "int"
```

`schema.sql`:

```sql
CREATE TABLE t (bits BIT(3) NOT NULL);
```

```sql
SELECT bits, CAST(bits AS CHAR) AS text, CONVERT(bits USING binary) AS raw FROM t
-- columns: bits: int (BIT(3))
-- columns: text: str | None (CHAR)
-- columns: raw: bytes (VARBINARY)
```

### Beside another type in SQLite

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
DECIMAL = "app.Money"
```

`schema.sql`:

```sql
CREATE TABLE t (price DECIMAL NOT NULL);
```

```sql
SELECT CASE WHEN price > 1 THEN price ELSE 'free' END AS label FROM t
-- columns: label: app.Money | str (None)
```

### Beside a column of its own SQL type in SQLite

The SQL type is that of both columns, whichever quotes the override uses.

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.types]
"t.state" = "typing.Literal['on', 'off']"
"t.mode" = 'typing.Literal["r", "w"]'
```

`schema.sql`:

```sql
CREATE TABLE t (state TEXT NOT NULL, mode TEXT NOT NULL, name TEXT NOT NULL);
```

```sql
SELECT COALESCE(state, name) AS a, COALESCE(mode, name) AS b FROM t
-- columns: a: typing.Literal['on', 'off'] | str (TEXT)
-- columns: b: typing.Literal["r", "w"] | str (TEXT)
```

```sql
SELECT state FROM t UNION SELECT name FROM t UNION SELECT 'x'
-- columns: state: typing.Literal['on', 'off'] | str (TEXT)
```

```sql
SELECT x FROM (SELECT mode AS x FROM t UNION SELECT 1) AS s
-- columns: x: typing.Literal["r", "w"] | int (None)
```

### In a JSON object

A type SQLTy has no JSON shape for is text, and `Any` where Python holds a container.

```toml
[tool.sqlty]
dialect = "postgres"

[tool.sqlty.types]
INT4RANGE = "app.Range"
INT8RANGE = "list[int]"
```

`schema.sql`:

```sql
CREATE TABLE t (small INT4RANGE NOT NULL, large INT8RANGE NOT NULL);
```

```sql
SELECT json_build_object('small', small, 'large', large) AS bounds FROM t
-- columns: bounds: typing.Any (JSON)
-- json: bounds: {small: string, large: any}
```
