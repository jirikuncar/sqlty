# Type overrides

`[tool.sqlty.types]` sets the Python type a converter above the driver gives a SQL
type or a column.

## By SQL type

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"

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
schema = "schema.sql"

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
schema = "schema.sql"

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
schema = "schema.sql"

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
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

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

## A CHECK constraint no longer narrows

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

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
schema = "schema.sql"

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
[tool.sqlty]
schema = "schema.sql"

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
schema = "schema.sql"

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
schema = "schema.sql"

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
