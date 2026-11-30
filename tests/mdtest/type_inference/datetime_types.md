# Datetime Type Inference

Each datetime SQL type, cast or typed literal, infers its Python `datetime` type.

## Datetime types and typed literals

```sql
-- Each datetime type infers its Python type
SELECT created_at::TIMESTAMP FROM events
-- inferred: tuple[datetime.datetime]

SELECT birth_date::DATE FROM users
-- inferred: tuple[datetime.date]

SELECT start_time::TIME FROM schedule
-- inferred: tuple[datetime.time]

SELECT duration::INTERVAL FROM tasks
-- inferred: tuple[datetime.timedelta]

-- Multiple datetime types
SELECT created_at::TIMESTAMP, birth_date::DATE, start_time::TIME FROM users
-- inferred: tuple[datetime.datetime, datetime.date, datetime.time]
```

A literal prefixed with its type, like `DATE '2024-01-01'`, has that type.

```sql
SELECT DATE '2024-01-01' AS d, TIME '12:00' AS t, TIMESTAMP '2024-01-01 00:00:00' AS ts,
       TIMESTAMPTZ '2024-01-01 00:00:00+00' AS tstz, INTERVAL '1 day' AS i
-- columns: d: datetime.date (DATE)
-- columns: t: datetime.time (TIME)
-- columns: ts: datetime.datetime (TIMESTAMP)
-- columns: tstz: datetime.datetime (TIMESTAMPTZ)
-- columns: i: datetime.timedelta (INTERVAL)
```

## EXTRACT and date_part

Each database gives `EXTRACT` its own result type, listed in [EXTRACT](extract.md). A year is never a `date`.

`schema.sql`:

```sql
CREATE TABLE orders (placed_at TIMESTAMP NOT NULL, d DATE NOT NULL);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

### DuckDB

Every part is a `BIGINT`, except `epoch` and `julian`, which are a `DOUBLE`.

```toml
[tool.sqlty]
dialect = "duckdb"
```

```sql
SELECT EXTRACT(YEAR FROM placed_at) AS year, EXTRACT(EPOCH FROM placed_at) AS epoch,
    EXTRACT(JULIAN FROM d) AS julian, date_part('year', placed_at) AS part,
    date_part('epoch', placed_at) AS part_epoch
FROM orders
-- columns: year: int (BIGINT)
-- columns: epoch: float (DOUBLE)
-- columns: julian: float (DOUBLE)
-- columns: part: int (BIGINT)
-- columns: part_epoch: float (DOUBLE)
```

### SQLite

SQLite has no `EXTRACT`: `strftime('%Y', x)` gives the year as text.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

# error: [rejected-query] "SQLite has no EXTRACT; use strftime"
q = SQL("--sql\nSELECT EXTRACT(YEAR FROM placed_at) AS year FROM orders")
r = SQL[tuple[str | None]]("--sql\nSELECT strftime('%Y', placed_at) AS year FROM orders")
```
