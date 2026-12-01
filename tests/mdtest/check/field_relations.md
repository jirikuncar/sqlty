# Which columns a field takes

A field takes a column whose type is a subtype of its own: `bool` of `int`, `int` of
`float` (and `float` of `complex`), every type of `object` and of a union holding it.
`Any`, on either side, takes everything; `Never` nothing but itself. A field of unknown
type takes every column, and a `NewType` those of its supertype. `int | None` takes `int`;
`None` is a matter of nullability, and a `Literal` field's values are checked against those
the query gives ([literals](literals.md)).

## Subtypes

```python
import typing
from typing import Any, Never, NewType, TypedDict
from sqlty import SQL

UserId = NewType("UserId", int)

class Row(TypedDict):
    exact: int
    widened: float
    promoted: complex
    narrowed: int
    bool_field: bool
    optional: int | None
    anything: Any
    with_any: int | Any
    wider_any: int | Any
    obj: object
    other_any: str | Any
    never: Never
    new: UserId
    literal: typing.Literal["x"]
    sequence: list[int]

# error: [column-type-mismatch] "Row.bool_field is bool but query column 'bool_field' infers int"
# error: [column-type-mismatch] "Row.narrowed is int but query column 'narrowed' infers float"
# error: [column-type-mismatch] "Row.never is Never but query column 'never' infers int"
q = SQL[Row]("--sql\nSELECT 1::INTEGER AS exact, 1::INTEGER AS widened, 1.5::FLOAT8 AS promoted, 1.5::FLOAT8 AS narrowed, 1::INTEGER AS bool_field, 1::INTEGER AS optional, 1::INTEGER AS anything, 1::INTEGER AS with_any, 1.5::FLOAT8 AS wider_any, 1::INTEGER AS obj, 1::INTEGER AS other_any, 1::INTEGER AS never, 1::INTEGER AS new, 'x'::TEXT AS literal, ARRAY[1] AS sequence")
```

## Unknown fields

A field of unknown type takes every column; a known one that does not take the column is
reported.

```python
from __future__ import annotations
from typing import TypedDict
from myapp.ids import UserId
from sqlty import SQL

UserName = str

class Row(TypedDict):
    id: UserId
    name: UserName | None
    missing: Undefined

# error: [column-type-mismatch] "Row.name is UserName but query column 'name' infers int"
q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id, 1::INTEGER AS name, 1::INTEGER AS missing")
```

## Resolved standard-library classes

```python
import uuid
from datetime import datetime
from typing import TypedDict
from sqlty import SQL

class Token(TypedDict):
    token_id: uuid.UUID
    created_at: datetime

q = SQL[Token]("--sql\nSELECT gen_random_uuid() AS token_id, now()::TIMESTAMP AS created_at")
# error: [column-type-mismatch] "Token.created_at is datetime but query column 'created_at' infers date"
r = SQL[Token]("--sql\nSELECT gen_random_uuid() AS token_id, '2000-01-01'::DATE AS created_at")
```

## Extra items

A column no key names is checked against `extra_items`, inherited by a subclass.

```python
from typing import ReadOnly, TypedDict
from sqlty import SQL

class Extra(TypedDict, extra_items=ReadOnly[int]):
    day: str

class ExtraChild(Extra):
    pass

q = SQL[Extra]("--sql\nSELECT 'x'::TEXT AS day, 1::INTEGER AS views")
# error: [column-type-mismatch]
r = SQL[Extra]("--sql\nSELECT 'x'::TEXT AS day, 1.5::FLOAT8 AS ratio")
# error: [column-type-mismatch]
s = SQL[ExtraChild]("--sql\nSELECT 'x'::TEXT AS day, 1.5::FLOAT8 AS ratio")
```
