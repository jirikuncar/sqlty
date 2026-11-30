# `Any` and Union Field Types

A field annotated `Any`, or a union containing `Any` or the inferred column
type, accepts the column: `column-type-mismatch` checks that the column's
values fit the field, not that the annotations are spelled the same.
`int` columns also fit `float` fields, but a narrower field such as `bool`
does not fit an `int` column. This holds whether field types are resolved at
runtime or read from source (when an import is unavailable).

```toml
[tool.sqlty]
dialect = "postgres"
```

## Annotation forms

Each accepted column fits its field, whether the annotations are resolved
or only read from source (an import is unavailable). A union containing the column type
accepts it, and `int` columns fit `float` fields. `extra_items=Any` accepts any extra column.
A `bool` field can't hold every `INTEGER` value, and a union without the column type
does not fit either.

```python
from dataclasses import dataclass
import typing
import typing as t
from typing import Annotated, Any, NamedTuple, Optional, Union
from typing import Any as A
from typing import TypedDict
from sqlty import SQL

class Ok(NamedTuple):
    a: Any
    b: int | Any
    c: Optional[Union[str, Any]]
    d: int | str
    e: float
    f: typing.Any
    g: t.Any
    h: A
    i: Annotated[int, "id"]

ok = SQL[Ok]("--sql\nSELECT a::TEXT, b::INTEGER, c::FLOAT, d::INTEGER, e::INTEGER, f::INTEGER, g::INTEGER, h::INTEGER, i::INTEGER FROM users")

@dataclass
class IdUnion:
    id: int | str

@dataclass
class Ratio:
    ratio: float

id_union = SQL[IdUnion]("--sql\nSELECT id::INTEGER FROM users")
ratio = SQL[Ratio]("--sql\nSELECT ratio::INTEGER FROM users")

class Metrics(TypedDict, extra_items=Any):
    day: str

metrics = SQL[Metrics]("--sql\nSELECT day::TEXT, ratio::FLOAT, views::INTEGER FROM stats")

class Row(NamedTuple):
    x: str | bytes
    y: bool

# error: [column-type-mismatch] "Row.x is str | bytes but query column 'x' infers int"
# error: [column-type-mismatch] "Row.y is bool but query column 'y' infers int"
q = SQL[Row]("--sql\nSELECT x::INTEGER, y::INTEGER FROM users")
```

The same fields read from source:

```python
import not_installed
import typing
import typing as t
from typing import Annotated, Any, NamedTuple, Optional, Union
from typing import Any as A
from sqlty import SQL

class Ok(NamedTuple):
    a: Any
    b: int | Any
    c: Optional[Union[str, Any]]
    d: int | str
    e: float
    f: typing.Any
    g: t.Any
    h: A
    i: Annotated[int, "id"]

ok = SQL[Ok]("--sql\nSELECT a::TEXT, b::INTEGER, c::FLOAT, d::INTEGER, e::INTEGER, f::INTEGER, g::INTEGER, h::INTEGER, i::INTEGER FROM users")

class Row(NamedTuple):
    x: str | bytes
    y: bool

# error: [column-type-mismatch] "Row.x is str | bytes but query column 'x' infers int"
# error: [column-type-mismatch] "Row.y is bool but query column 'y' infers int"
q = SQL[Row]("--sql\nSELECT x::INTEGER, y::INTEGER FROM users")
```

## Union without the column type still mismatches

```python
import not_installed
from typing import TypedDict
from sqlty import SQL

class Row(TypedDict):
    id: str | bytes

# error: [column-type-mismatch] "Row.id is str | bytes but query column 'id' infers int"
q = SQL[Row]("--sql\nSELECT id::INTEGER FROM users")
```
