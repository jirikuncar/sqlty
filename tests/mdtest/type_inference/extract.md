# EXTRACT

The type of `EXTRACT(field FROM x)` depends on the dialect, and in ClickHouse and
DuckDB on the field.

`schema.sql`:

```sql
CREATE TABLE orders (id INT PRIMARY KEY, placed_at TIMESTAMP NOT NULL, shipped DATE)
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

## PostgreSQL

`numeric` for every field since PostgreSQL 14; `date_part` stays `double precision`.

```toml
[tool.sqlty]
dialect = "postgres"
```

```sql
SELECT EXTRACT(YEAR FROM placed_at) AS y, EXTRACT(EPOCH FROM placed_at) AS e, date_part('year', placed_at) AS p, EXTRACT(DAY FROM shipped) AS d FROM orders
-- columns: y: decimal.Decimal (DECIMAL)
-- columns: e: decimal.Decimal (DECIMAL)
-- columns: p: float (DOUBLE)
-- columns: d: decimal.Decimal | None (DECIMAL)
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT EXTRACT(YEAR FROM placed_at) AS y, EXTRACT(DAY FROM shipped) AS d FROM orders
-- columns: y: int (BIGINT)
-- columns: d: int | None (BIGINT)
```

## DuckDB

`BIGINT`, except `epoch` and `julian`, which are `DOUBLE`.

```toml
[tool.sqlty]
dialect = "duckdb"
```

```sql
SELECT EXTRACT(YEAR FROM placed_at) AS y, EXTRACT(EPOCH FROM placed_at) AS e, EXTRACT(DAY FROM shipped) AS d,
    EXTRACT(JULIAN FROM shipped) AS j, date_part('year', placed_at) AS part, date_part('epoch', placed_at) AS part_epoch
FROM orders
-- columns: y: int (BIGINT)
-- columns: e: float (DOUBLE)
-- columns: d: int | None (BIGINT)
-- columns: j: float | None (DOUBLE)
-- columns: part: int (BIGINT)
-- columns: part_epoch: float (DOUBLE)
```

## ClickHouse

`EXTRACT(YEAR FROM x)` is `toYear(x)`, a `UInt16`.

```toml
[tool.sqlty]
dialect = "clickhouse"
```

```sql
SELECT EXTRACT(YEAR FROM placed_at) AS y, EXTRACT(MONTH FROM placed_at) AS m, EXTRACT(EPOCH FROM placed_at) AS e, EXTRACT(CENTURY FROM placed_at) AS c FROM orders
-- columns: y: int (USMALLINT)
-- columns: m: int (UTINYINT)
-- columns: e: int (UINT)
-- columns: c: int (BIGINT)
```

## Generic SQL

Follows PostgreSQL.

```toml
[tool.sqlty]
dialect = "generic"
```

```sql
SELECT EXTRACT(YEAR FROM placed_at) AS y FROM orders
-- columns: y: decimal.Decimal (DECIMAL)
```

## SQLite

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
