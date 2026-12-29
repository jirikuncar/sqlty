---
order: 20
group: "row-type"
severity: "error"
fixable: false
summary: "Row type field can't hold its column's values"
origin: "Python"
---

# column-type-mismatch

Default severity: **error**

## What it does

Checks each field type of a user-defined row type against the type inferred
for the matching query column, and each extra column against a TypedDict's
`extra_items` type.

## Why is this bad?

The annotation promises a type the database won't return, so type checkers
validate code against the wrong row.

## Example

```python
from datetime import datetime
from typing import NamedTuple

from sqlty import SQL


class Event(NamedTuple):
    id: int
    created_at: str


# error: [column-type-mismatch] "Event.created_at is str but query column 'created_at' infers datetime.datetime"
q = SQL[Event]("--sql\nSELECT id::INTEGER, created_at::TIMESTAMP FROM events")
```

`from datetime import datetime` and `datetime.datetime` are equivalent: types
are resolved, not compared by spelling.

A field passes when it can hold every value of its column: `Any`, a union
containing `Any` or the column type, and `float` for an `int` column are
accepted. A narrower field, such as `bool` for an `INTEGER` column, is not.

```python
from typing import Any, NamedTuple

from sqlty import SQL


class Row(NamedTuple):
    id: Any
    total: float | None
    active: bool


# error: [column-type-mismatch] "Row.active is bool but query column 'active' infers int"
q = SQL[Row]("--sql\nSELECT id::INTEGER, total::INTEGER, active::INTEGER FROM orders")
```

A `NewType` field is accepted wherever its supertype is, unless
[`types`](../configuration.md#types) ties it to a column, and a parametrised
generic such as `list[str]` or `dict[str, int]` for a column that infers `list`
or `dict` (element types are not compared; a JSON column infers `Any`, which
any field accepts):

```python
from typing import NamedTuple, NewType

from sqlty import SQL

UserId = NewType("UserId", int)


class User(NamedTuple):
    id: UserId
    tags: list[str]


q = SQL[User]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
# error:
```

With [`driver`](../configuration.md#driver), a column the driver loads as its own class,
such as psycopg's `Range`, needs a field of that class:

```toml
[tool.sqlty]
driver = "psycopg"
```

```python
from typing import TypedDict

from psycopg.types.range import Range

from sqlty import SQL


class Seats(TypedDict):
    seats: Range[int]


class Count(TypedDict):
    seats: int


q = SQL[Seats]("--sql\nSELECT int4range(1, 5) AS seats")
# error: [column-type-mismatch] "Count.seats is int but query column 'seats' infers psycopg.types.range.Range[int]"
n = SQL[Count]("--sql\nSELECT int4range(1, 5) AS seats")
```

The element type of the field's class is not compared. asyncpg's `Point`, `Line`,
`LineSegment`, `Box` and `Circle` also fit a `tuple`, and a Pydantic model that is not strict
reads those, `Path`, `Polygon`, `BitString` and psycopg's `Multirange` into a `list`, `tuple`,
`set` or `frozenset`.
