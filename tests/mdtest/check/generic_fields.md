# Parametrised Generic and `NewType` Fields

Array columns infer a bare `list`, which a `list[str]` or `list[Any]` field
accepts. A `NewType` field accepts the columns its supertype accepts. This
holds whether field types are resolved at runtime or read from source (when
an import is unavailable).

```toml
[tool.sqlty]
dialect = "postgres"
```

## `list[...]` and `NewType` fields

Parametrised tuple items are not stale. Only an item that is exactly `list[...]` refines an
inferred `list`; `list[str] | str` and `list[str] | None` are reported.

Array columns infer a bare `list`, so the element type of a `list[...]` field is not
compared: a `list[int]` field on a `TEXT[]` column is accepted.

```python
from typing import Any, NewType, Optional, TypedDict
from sqlty import SQL

UserId = NewType("UserId", int)
AdminId = NewType("AdminId", UserId)
Tags = NewType("Tags", list[str])
Name = NewType("Name", str)

class RowAny(TypedDict):
    id: int
    tags: list[Any]

class RowStr(TypedDict):
    id: UserId
    tags: list[str]

class Row(TypedDict):
    id: Name
    tags: dict[str, str]

class Nested(TypedDict):
    tags: Optional[list[str]]
    labels: list[str] | None
    grid: list[list[int]]

class Ids(TypedDict):
    id: AdminId
    tags: Tags

class Bad(TypedDict):
    id: AdminId

class Elements(TypedDict):
    tags: list[int]

a = SQL[RowAny]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
b = SQL[RowStr]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
# error: [column-type-mismatch] "Row.id is Name but query column 'id' infers int"
# error: [column-type-mismatch] "Row.tags is dict[str, str] but query column 'tags' infers list"
c = SQL[Row]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
d = SQL[tuple[int, list[str]]]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
# error: [stale-type] "SQL[tuple[int, list[str] | str]] should be SQL[tuple[int, list[str]]]"
e = SQL[tuple[int, list[str] | str]]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
# error: [stale-type] "SQL[tuple[int, list[str] | None]] should be SQL[tuple[int, list[str]]]"
f = SQL[tuple[int, list[str] | None]]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
g = SQL[Nested]("--sql\nSELECT tags::TEXT[], labels::TEXT[], grid::INTEGER[][] FROM users")
h = SQL[Ids]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
# error: [column-type-mismatch] "Bad.id is AdminId but query column 'id' infers str"
i = SQL[Bad]("--sql\nSELECT id::TEXT FROM users")
j = SQL[Elements]("--sql\nSELECT tags::TEXT[] FROM users")
```

## `typing` generic aliases without runtime resolution

Field types are read from source, when an import is unavailable.

```python
import not_installed
import typing
import typing as t
from typing import Dict, List as L, NewType, Optional, TypedDict
from sqlty import SQL

UserId = NewType("UserId", int)

class Plain(TypedDict):
    id: UserId
    tags: list[str]

class Row(TypedDict):
    a: t.List[str]
    b: typing.List[str]
    c: Optional[L[int]]

class Bad(TypedDict):
    tags: Dict[str, str]

p = SQL[Plain]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
q = SQL[Row]("--sql\nSELECT a::TEXT[], b::TEXT[], c::INTEGER[] FROM users")
# error: [column-type-mismatch] "Bad.tags is Dict[str, str] but query column 'tags' infers list"
r = SQL[Bad]("--sql\nSELECT tags::TEXT[] FROM users")
```

## `NewType` of a `NewType` and of `list[str]`, without runtime resolution

```python
import not_installed
from typing import NewType, TypedDict
from sqlty import SQL

UserId = NewType("UserId", int)
AdminId = NewType("AdminId", UserId)
Tags = NewType("Tags", list[str])

class Row(TypedDict):
    id: AdminId
    tags: Tags

class Bad(TypedDict):
    id: AdminId

q = SQL[Row]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
# error: [column-type-mismatch] "Bad.id is AdminId but query column 'id' infers str"
r = SQL[Bad]("--sql\nSELECT id::TEXT FROM users")
```

## Parametrised tuple items are kept by `--fix`

```python
from sqlty import SQL

q = SQL[tuple[int, list[str]]]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
# fixed: from sqlty import SQL
# fixed:
# fixed: q = SQL[tuple[int, list[str]]]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
```

## Changed tuple items are still stale

```python
from sqlty import SQL

# error: [narrow-type] "SQL[tuple[str, list[str]]] should be SQL[tuple[int, list[str]]]"
q = SQL[tuple[str, list[str]]]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
# fixed: from sqlty import SQL
# fixed:
# fixed: q = SQL[tuple[int, list[str]]]("--sql\nSELECT id::INTEGER, tags::TEXT[] FROM users")
```

## `NewType` fields imported from another module

A `NewType` imported from a helper module is resolved in a `TypedDict` and a `BaseModel`
alike, and named by the module that defines it.

`ids.py`:

```python
from typing import NewType

CouponId = NewType("CouponId", int)
```

```python
from typing import Annotated, LiteralString, TypedDict
from pydantic import BaseModel
from sqlty import SQL
from ids import CouponId

def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> T: ...

class Typed(TypedDict):
    coupon_id: CouponId

class Model(BaseModel):
    coupon_id: CouponId

class Bad(BaseModel):
    coupon_id: CouponId

# error: [nullable-mismatch] "Typed.coupon_id is ids.CouponId but query column 'coupon_id' can be NULL"
a = fetch_one("SELECT CASE WHEN random() > 0.5 THEN 1 END AS coupon_id", Typed)
# error: [nullable-mismatch] "Model.coupon_id is ids.CouponId but query column 'coupon_id' can be NULL"
b = fetch_one("SELECT CASE WHEN random() > 0.5 THEN 1 END AS coupon_id", Model)
# error: [column-type-mismatch] "Bad.coupon_id is CouponId but query column 'coupon_id' infers str"
c = fetch_one("SELECT 'x'::TEXT AS coupon_id", Bad)
ok = fetch_one("SELECT 1 AS coupon_id", Model)
```
