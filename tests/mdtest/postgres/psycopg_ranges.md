# Ranges with `driver = "psycopg"`

`schema.sql`:

```sql
CREATE TABLE bookings (id integer PRIMARY KEY, during tstzrange NOT NULL, days daterange, spans int4multirange[]);
```

## Without a driver, a range has no Python type

```toml
[tool.sqlty]
schema = "schema.sql"
```

```python
from sqlty import SQL

# error: [unknown-type] "column `bookings.during` has type `TSTZRANGE`, which has no Python type"
q = SQL[tuple[int]]("--sql\nSELECT id, during FROM bookings")
```

A range an expression builds is untyped for the same reason, and named by its type:

```python
from sqlty import SQL

# error: [unknown-type] "expression `int4range(1, 2)` has type `INT4RANGE`, which has no Python type"
a = SQL[tuple[object]]("--sql\nSELECT int4range(1, 2)")
# error: [unknown-type] "expression `int4range(1, 2) * int4range(1, 3)` has type `INT4RANGE`, which has no Python type"
b = SQL[tuple[object]]("--sql\nSELECT int4range(1, 2) * int4range(1, 3)")
# error: [unknown-type] "expression `int4multirange(int4range(1, 2))` has type `INT4MULTIRANGE`, which has no Python type"
c = SQL[tuple[object]]("--sql\nSELECT int4multirange(int4range(1, 2))")
# error: [unknown-type] "column `bookings.during` has type `TSTZRANGE`, which has no Python type"
d = SQL[tuple[object]]("--sql\nSELECT range_merge(range_agg(during)) FROM bookings")
# error: [unknown-type] "expression `int4range(1, 2)` has type `INT4RANGE`, which has no Python type"
e = SQL[tuple[object]]("--sql\nSELECT r FROM int4range(1, 2) AS r")
```

## With psycopg

```toml
[tool.sqlty]
schema = "schema.sql"
driver = "psycopg"
```

### Row types are checked against psycopg's classes

```python
from datetime import date, datetime
from typing import TypedDict
from psycopg.types.multirange import Multirange
from psycopg.types.range import Range
from sqlty import SQL

class Booking(TypedDict):
    id: int
    during: Range[datetime]
    days: Range[date] | None
    spans: list[Multirange[int]] | None

class Bounds(TypedDict):
    start: datetime | None
    end: date | None

q = SQL[Booking]("--sql\nSELECT id, during, days, spans FROM bookings")
b = SQL[Bounds]("--sql\nSELECT lower(during) AS start, upper(days) AS end FROM bookings")

class Short(TypedDict):
    days: Range[date]

s = SQL[Short]("--sql\nSELECT days FROM bookings")
# error: [narrow-type] "SQL[tuple[int, Range[date]]] should be SQL[tuple[int, Range[datetime]]]"
t = SQL[tuple[int, Range[date]]]("--sql\nSELECT id, during FROM bookings")
```

`Range` is not read from psycopg's source, so a field annotated with it is
undecided: a wrong element type or a missing `| None` is not reported. An inline
`tuple` is compared as text, so `narrow-type` above names the type the query returns.

### Range functions are typed

```python
from datetime import date, datetime
from decimal import Decimal
from psycopg.types.multirange import Multirange
from psycopg.types.range import Range
from sqlty import SQL

# error:
a = SQL[tuple[Range[int], Range[int], Range[Decimal]]]("--sql\nSELECT int4range(1, 2), int8range(1, 2, '[]'), numrange(1, 2)")
b = SQL[tuple[Range[datetime], Range[datetime], Range[date]]]("--sql\nSELECT tsrange(localtimestamp, localtimestamp), tstzrange(now(), now()), daterange(current_date, current_date)")
c = SQL[tuple[Multirange[int], Multirange[int]]]("--sql\nSELECT int4multirange(int4range(1, 2)), multirange(int4range(1, 2))")
d = SQL[tuple[Multirange[datetime] | None, Range[datetime] | None]]("--sql\nSELECT range_agg(during), range_merge(range_agg(during)) FROM bookings")
e = SQL[tuple[Range[datetime], Range[datetime]]]("--sql\nSELECT range_intersect_agg(during), range_merge(during, during) FROM bookings GROUP BY during")
f = SQL[tuple[Range[int], Range[int], Range[int]]]("--sql\nSELECT int4range(1, 5) * int4range(3, 7), int4range(1, 5) + int4range(3, 7), int4range(1, 5) - int4range(3, 7)")
g = SQL[tuple[Range[int], Range[int]]]("--sql\nSELECT coalesce(int4range(1, 2), int4range(1, 3)), (SELECT int4range(1, 2))")
h = SQL[tuple[Range[int]]]("--sql\nSELECT int4range(1, 2) UNION SELECT int4range(1, 3)")
i = SQL[tuple[Range[int]]]("--sql\nSELECT r FROM int4range(1, 2) AS r")
```

### A NULL bound is an open end

PostgreSQL's range constructors take NULL as "no bound", so they never give NULL. Those of
a multirange, and `range_merge`, give NULL for a NULL argument.

```sql
SELECT tstzrange(now(), NULL) AS open, daterange(lower(days), upper(days), '[]') AS days, int4range(NULL, NULL) AS i4, int8range(NULL, id) AS i8, numrange(id, NULL) AS n, tsrange(NULL, localtimestamp) AS ts, datemultirange(days) AS multi, range_merge(days, days) AS merged FROM bookings
-- inferred: tuple[psycopg.types.range.Range[datetime.datetime], psycopg.types.range.Range[datetime.date], psycopg.types.range.Range[int], psycopg.types.range.Range[int], psycopg.types.range.Range[decimal.Decimal], psycopg.types.range.Range[datetime.datetime], psycopg.types.multirange.Multirange[datetime.date] | None, psycopg.types.range.Range[datetime.date] | None]
```

### An untyped construct is still reported

```python
from sqlty import SQL

# error: [unsupported-syntax] "expression `1 OPERATOR(pg_catalog.+) 1` is not typed"
q = SQL[tuple[object]]("--sql\nSELECT 1 OPERATOR(pg_catalog.+) 1")
```

### `rewrite` imports psycopg's module

```python
q = "--sql\nSELECT id, during FROM bookings"
# rewritten-file: import datetime
# rewritten-file: import psycopg.types.range
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[int, psycopg.types.range.Range[datetime.datetime]]]("--sql\nSELECT id, during FROM bookings")
```

### `types` replaces an entry

```toml
[tool.sqlty.types]
TSTZRANGE = "str"
```

```sql
SELECT during, days FROM bookings
-- columns: during: str (TSTZRANGE)
-- columns: days: psycopg.types.range.Range[datetime.date] | None (DATERANGE)
```

## Other dialects ignore the driver

```toml
[tool.sqlty]
dialect = "sqlite"
driver = "psycopg"
```

```sql
SELECT CAST(x AS INT4RANGE) AS a
-- columns: a: int (INT4RANGE)
```
