# Literal annotations against value sets

A field annotated with a `Literal` is compared with the values its query column can take.
`literal-mismatch` (error) reports values the annotation misses; `redundant-literal`
(off by default) reports values it lists that the column never takes. A field that takes
values by class (`str`, `int`, `Any`, an enum class) is never reported, except a
`str` enum field of a Pydantic model.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TYPE mood AS ENUM ('sad', 'ok', 'happy');
CREATE DOMAIN grade AS integer CHECK (VALUE IN (1, 2, 3));
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN ('pending', 'paid', 'refunded')),
    priority INTEGER CHECK (priority IN (1, 2, 3)),
    mood mood NOT NULL,
    grade grade NOT NULL,
    note TEXT
);
```

## Row types against value sets

A `Literal` that covers the values is clean. `None` in the annotation is `nullable-mismatch`'s
business, not this rule's. A `CASE` that maps a value away leaves it out of the column it returns in
`ELSE`. A field that takes values by class and an unknown column are never reported.

```python
import enum
from typing import Annotated, Any, Literal, LiteralString, NamedTuple, TypedDict

from sqlty import SQL


class Order(TypedDict):
    id: int
    status: Literal["pending", "paid"]
    priority: Literal[1, 2]


class Covered(TypedDict):
    id: int
    status: Literal["pending", "paid", "refunded"]


class Nullable(TypedDict):
    priority: Literal[1, 2, 3] | None
    note: Literal["a"] | None


class Person(TypedDict):
    mood: Literal["sad", "ok"]
    grade: Literal[1, 2]


class Row(TypedDict):
    kind: Literal["a", "b"]
    size: Literal["s", "m"]
    state: Literal["pending", "paid"]


class Cased(NamedTuple):
    status: Literal["pending", "paid"]


class Status(enum.StrEnum):
    PENDING = "pending"


class ByClass(TypedDict):
    a: str
    b: Any
    c: object
    d: Status
    e: str | Literal["x"]
    f: int | None


class Unknown(TypedDict):
    name: Literal["a"]
    note: Literal["a"] | None


def fetch[T](query: Annotated[LiteralString, SQL], row: type[T]) -> list[T]:
    raise NotImplementedError


# A Literal that misses values, and a nullable column
# error: [literal-mismatch] "Order.status is Literal['pending', 'paid'] but query column 'status' can be 'refunded'"
# error: [literal-mismatch] "Order.priority is Literal[1, 2] but query column 'priority' can be 3"
# error: [nullable-mismatch] "Order.priority is Literal[1, 2] but query column 'priority' can be NULL"
q = SQL[Order]("--sql\nSELECT id, status, priority FROM orders")
covered = SQL[Covered]("--sql\nSELECT id, status FROM orders")
nullable = SQL[Nullable]("--sql\nSELECT priority, note FROM orders")

# Enums and domains
# error: [literal-mismatch] "Person.mood is Literal['sad', 'ok'] but query column 'mood' can be 'happy'"
# error: [literal-mismatch] "Person.grade is Literal[1, 2] but query column 'grade' can be 3"
person = SQL[Person]("--sql\nSELECT mood, grade FROM orders")

# Constants, CASE and UNION
# error: [literal-mismatch] "Row.size is Literal['s', 'm'] but query column 'size' can be 'l'"
# error: [literal-mismatch] "Row.state is Literal['pending', 'paid'] but query column 'state' can be 'refunded', 'void'"
constants = SQL[Row](
    "--sql\nSELECT 'a' AS kind, CASE WHEN id > 1 THEN 's' WHEN id > 0 THEN 'm' ELSE 'l' END AS size, "
    "status AS state FROM orders UNION ALL SELECT 'b', 's', 'void' FROM orders"
)
cased = SQL[Cased]("--sql\nSELECT CASE WHEN status = 'refunded' THEN 'pending' ELSE status END AS status FROM orders")

by_class = SQL[ByClass](
    "--sql\nSELECT status AS a, status AS b, status AS c, status AS d, status AS e, priority AS f "
    "FROM orders"
)
unknown = SQL[Unknown]("--sql\nSELECT id::TEXT AS name, note FROM orders")

# Helper row types
# error: [literal-mismatch] "tuple[int, Literal['pending']] item 1 is Literal['pending'] but query column 'status' can be 'paid', 'refunded'"
rows = fetch("SELECT id, status FROM orders", tuple[int, Literal["pending"]])
rows = fetch("SELECT id, status FROM orders", tuple[int, Literal["pending", "paid", "refunded"]])
rows = fetch("SELECT id, status FROM orders", tuple[int, str])
```

## `str` enum fields of a Pydantic model

Pydantic validates a field typed with a `str` enum by value, so it is compared with the
column's values like a `Literal` of them: a value the class misses fails validation. A
`TypedDict`, `NamedTuple` or dataclass field keeps its class: the driver returns a `str`
there, and a psycopg-registered enum maps by member name. Members are read from the class
body of the module, as for parameters; a `_missing_` hook accepts other values, so its class
is not compared.

```python
import enum

import pydantic
from sqlty import SQL


class Mood(enum.StrEnum):
    SAD = "sad"
    OK = "ok"


class AllMoods(enum.StrEnum):
    SAD = "sad"
    OK = "ok"
    HAPPY = "happy"


class Counted(enum.StrEnum):
    SAD = enum.auto()


class Lenient(enum.StrEnum):
    SAD = "sad"

    @classmethod
    def _missing_(cls, value: object) -> "Lenient":
        return cls.SAD


class Person(pydantic.BaseModel):
    mood: Mood


class Forgiving(pydantic.BaseModel):
    mood: Lenient


class Maybe(pydantic.BaseModel):
    mood: Mood | None


class Covered(pydantic.BaseModel):
    mood: AllMoods


class Unread(pydantic.BaseModel):
    mood: Counted


# error: [literal-mismatch] "Person.mood is Literal['sad', 'ok'] but query column 'mood' can be 'happy'"
person = SQL[Person]("--sql\nSELECT mood FROM orders")
# error: [literal-mismatch] "Maybe.mood is Literal['sad', 'ok'] | None but query column 'mood' can be 'happy'"
maybe = SQL[Maybe]("--sql\nSELECT mood FROM orders")
covered = SQL[Covered]("--sql\nSELECT mood FROM orders")
unread = SQL[Unread]("--sql\nSELECT mood FROM orders")
forgiving = SQL[Forgiving]("--sql\nSELECT mood FROM orders")
```

## redundant-literal

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
redundant-literal = "warn"
```

```python
from typing import Literal, TypedDict

from sqlty import SQL


class Order(TypedDict):
    status: Literal["pending", "paid", "refunded", "void"]
    mood: Literal["sad", "ok", "happy"]


# error: [redundant-literal] "Order.status is Literal['pending', 'paid', 'refunded', 'void'] but query column 'status' is never 'void'"
q = SQL[Order]("--sql\nSELECT status, mood FROM orders")
# On a `SQL[tuple[...]]` item it is reported too
# error: [redundant-literal] "but its query column is never 'void'"
t = SQL[tuple[Literal["pending", "paid", "refunded", "void"]]]("--sql\nSELECT status FROM orders")


class Exact(TypedDict):
    status: Literal["pending", "paid", "refunded"]
    mood: Literal["sad", "ok", "happy"]


class Plain(TypedDict):
    status: str


exact = SQL[Exact]("--sql\nSELECT status, mood FROM orders")
plain = SQL[Plain]("--sql\nSELECT status FROM orders")
exact_item = SQL[tuple[Literal["pending", "paid", "refunded"]]]("--sql\nSELECT status FROM orders")
```

A `Literal` that misses a value is `literal-mismatch`, not `redundant-literal`, even when
it lists another one that cannot occur.

```python
from typing import Literal, TypedDict

from sqlty import SQL


class Order(TypedDict):
    status: Literal["pending", "void"]


# error: [literal-mismatch] "Order.status is Literal['pending', 'void'] but query column 'status' can be 'paid', 'refunded'"
q = SQL[Order]("--sql\nSELECT status FROM orders")
```

## SQL[tuple[...]] rows

A `Literal` item of a `SQL[tuple[...]]` wrapper is compared with the inferred values by set,
so quotes, order, the module spelling and repeats do not make it stale. A `Literal` that misses a
value is `literal-mismatch`, not `stale-type`, and one that differs in `None` is stale.

```python
from typing import Literal

from sqlty import SQL

a = SQL[tuple[int, Literal["pending", "paid", "refunded"]]]("--sql\nSELECT id, status FROM orders")
b = SQL[tuple[int, Literal['refunded', 'paid', 'pending', 'paid']]]("--sql\nSELECT id, status FROM orders")
c = SQL[tuple[int, typing.Literal["paid", "pending", "refunded"]]]("--sql\nSELECT id, status FROM orders")
d = SQL[tuple[Literal[1, 2, 3] | None]]("--sql\nSELECT priority FROM orders")
# error: [literal-mismatch] "but its query column can be 'paid', 'refunded'"
e = SQL[tuple[int, Literal["pending"]]]("--sql\nSELECT id, status FROM orders")
# error: [narrow-type] "should be SQL[tuple[typing.Literal[1, 2, 3] | None]]"
f = SQL[tuple[Literal[1, 2, 3]]]("--sql\nSELECT priority FROM orders")
```

`check --fix` leaves them alone.

```python
from typing import Literal

from sqlty import SQL

a = SQL[tuple[Literal["paid", "pending", "refunded"]]]("--sql\nSELECT status FROM orders")
# fixed: from typing import Literal
# fixed:
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL[tuple[Literal["paid", "pending", "refunded"]]]("--sql\nSELECT status FROM orders")
```
