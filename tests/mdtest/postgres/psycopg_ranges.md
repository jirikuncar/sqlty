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

### A field of another type cannot hold a range

```python
from dataclasses import dataclass
from datetime import datetime
from typing import Any, NewType, TypedDict
from psycopg.types.range import Range
from pydantic import BaseModel
from sqlty import SQL

Stay = NewType("Stay", str)

class Period(Range[datetime]): ...

class During(TypedDict):
    during: int

class Days(TypedDict):
    days: str | None

class Spans(TypedDict):
    spans: int | None

class Named(TypedDict):
    during: Stay

class Merged(TypedDict):
    merged: datetime | None

@dataclass
class Fits:
    during: object
    days: Any
    id: int

class Own(TypedDict):
    during: Period

class Lax(BaseModel):
    during: list[Any]

# error: [column-type-mismatch] "During.during is int but query column 'during' infers psycopg.types.range.Range[datetime.datetime]"
a = SQL[During]("--sql\nSELECT during FROM bookings")
# error: [column-type-mismatch] "Days.days is str but query column 'days' infers psycopg.types.range.Range[datetime.date]"
b = SQL[Days]("--sql\nSELECT days FROM bookings")
# error: [column-type-mismatch] "Spans.spans is int but query column 'spans' infers list[psycopg.types.multirange.Multirange[int]]"
c = SQL[Spans]("--sql\nSELECT spans FROM bookings")
# error: [column-type-mismatch] "Named.during is Stay but query column 'during' infers psycopg.types.range.Range[datetime.datetime]"
d = SQL[Named]("--sql\nSELECT during FROM bookings")
# error: [column-type-mismatch] "Merged.merged is datetime but query column 'merged' infers psycopg.types.range.Range[datetime.datetime]"
e = SQL[Merged]("--sql\nSELECT range_merge(range_agg(during)) AS merged FROM bookings")
f = SQL[Fits]("--sql\nSELECT during, days, id FROM bookings")
g = SQL[Own]("--sql\nSELECT during FROM bookings")
# error: [column-type-mismatch] "Lax.during is list[Any] but query column 'during' infers psycopg.types.range.Range[datetime.datetime]"
h = SQL[Lax]("--sql\nSELECT during FROM bookings")
```

Pydantic fills a collection from a multirange, which is a sequence, unless the model is strict:

```python
from psycopg.types.range import Range
from pydantic import BaseModel, ConfigDict
from sqlty import SQL

class Lists(BaseModel):
    a: list[Range[int]]
    b: tuple[Range[int], ...]
    c: set[Range[int]]
    d: frozenset[Range[int]]

class Text(BaseModel):
    a: str

class Strict(BaseModel):
    model_config = ConfigDict(strict=True)
    a: list[Range[int]]

q = SQL[Lists]("--sql\nSELECT int4multirange() AS a, int4multirange() AS b, int4multirange() AS c, int4multirange() AS d")
# error: [column-type-mismatch]
t = SQL[Text]("--sql\nSELECT int4multirange() AS a")
# error: [column-type-mismatch]
s = SQL[Strict]("--sql\nSELECT int4multirange() AS a")
```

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

### A column tied to a `NewType` of `Range` is undecided

```toml
[tool.sqlty.types]
"bookings.during" = "app.Stay"
```

`app.py`:

```python
from datetime import datetime
from typing import NewType
from psycopg.types.range import Range

Stay = NewType("Stay", Range[datetime])
```

```python
from typing import TypedDict
from sqlty import SQL

class During(TypedDict):
    during: int

# error:
q = SQL[During]("--sql\nSELECT during FROM bookings")
```

### A class of your own in `types` is unknown

```toml
[tool.sqlty.types]
TSTZRANGE = "app.Period"
```

```python
from typing import TypedDict
from sqlty import SQL

class During(TypedDict):
    during: int

# error:
q = SQL[During]("--sql\nSELECT during FROM bookings")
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
