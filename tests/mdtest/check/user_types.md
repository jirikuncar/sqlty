# User-Defined Type Checking

Validates that SQL[UserType](...) annotations match the query columns
structurally, supporting TypedDict, NamedTuple, dataclass, and Pydantic
BaseModel types.

```toml
[tool.sqlty]
dialect = "postgres"
```

## Row types against columns

A row type whose fields fit the columns is accepted, here a Pydantic model.

A field name that no column matches is reported for a `TypedDict`. A field type that
differs from the column type is reported. When both count and type mismatches exist,
the count is reported first.

A row type is checked against the query that follows the marker on its line too.

```python
from typing import NamedTuple, TypedDict
import datetime
import uuid
from pydantic import BaseModel
from sqlty import SQL

class UserModel(BaseModel):
    id: int
    name: str
    email: str

ok = SQL[UserModel]("--sql\nSELECT id::INTEGER, name::TEXT, email::VARCHAR FROM users")

class UserRow(TypedDict):
    user_id: int
    username: str

# error: [typeddict-key-mismatch] "UserRow has no key for query column 'id'"
# error: [typeddict-key-mismatch] "UserRow has no key for query column 'name'"
# error: [typeddict-key-mismatch] "UserRow.user_id is required but missing from query"
# error: [typeddict-key-mismatch] "UserRow.username is required but missing from query"
keys = SQL[UserRow]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

class EventRow(NamedTuple):
    id: int
    created_at: str

# error: [column-type-mismatch] "EventRow.created_at is str but query column 'created_at' infers datetime.datetime"
event = SQL[EventRow]("--sql\nSELECT id::INTEGER, created_at::TIMESTAMP FROM events")

class TokenRow(TypedDict):
    token_id: str

# error: [column-type-mismatch] "TokenRow.token_id is str but query column 'token_id' infers uuid.UUID"
token = SQL[TokenRow]("--sql\nSELECT token_id::UUID FROM tokens")

class WrongType(TypedDict):
    bad_name: str

# error: [column-count-mismatch] "WrongType has 1 fields but query returns 2 columns"
count = SQL[WrongType]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

class Row(NamedTuple):
    id: str

# error: [column-type-mismatch] "Row.id is str but query column 'id' infers int"
tab = SQL[Row]("--sql\tSELECT 1::INTEGER AS id")
# error: [column-type-mismatch] "Row.id is str but query column 'id' infers int"
glued = SQL[Row]("--sqlSELECT 1::INTEGER AS id")
```

### Each kind of row class

TypedDict, NamedTuple, dataclass and pydantic rows with matching fields give no diagnostics.
A field of `int | None` matches an `int` column. A row type the source does not define cannot
be validated, so it is not reported. The field count and the field types are each checked.
`datetime.datetime`, `date` and `UUID` fields match their columns, imported as a module
attribute or by name.

```python
import datetime
import uuid
from dataclasses import dataclass
from datetime import date
from decimal import Decimal
from typing import NamedTuple, TypedDict
from uuid import UUID

from pydantic import BaseModel
from sqlty import SQL

class OkDict(TypedDict):
    id: int
    name: str

ok_dict = SQL[OkDict]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

class OkTuple(NamedTuple):
    id: int
    name: str

ok_tuple = SQL[OkTuple]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

@dataclass
class Item:
    id: int
    name: str
    price: Decimal

ok_item = SQL[Item]("--sql\nSELECT id::INTEGER, name::TEXT, price::NUMERIC FROM products")

class Account(BaseModel):
    id: int
    name: str

ok_account = SQL[Account]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

class Nullable(TypedDict):
    id: int | None
    name: str

ok_nullable = SQL[Nullable]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

ok_external = SQL[SomeExternalType]("--sql\nSELECT id::INTEGER FROM t")

class Event(TypedDict):
    id: int
    created_at: datetime.datetime

ok_event = SQL[Event]("--sql\nSELECT id::INTEGER, created_at::TIMESTAMP FROM events")

class Token(TypedDict):
    token_id: uuid.UUID

ok_token = SQL[Token]("--sql\nSELECT token_id::UUID FROM tokens")

class Record(TypedDict):
    event_date: date

ok_record = SQL[Record]("--sql\nSELECT event_date::DATE FROM records")

class Named(TypedDict):
    token_id: UUID

ok_named = SQL[Named]("--sql\nSELECT token_id::UUID FROM tokens")

class User(TypedDict):
    id: int
    name: str
    email: str

# error: [column-count-mismatch] "User has 3 fields but query returns 2 columns"
q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

@dataclass
class Product:
    id: int

# error: [column-count-mismatch] "Product has 1 fields but query returns 2 columns"
product = SQL[Product]("--sql\nSELECT id::INTEGER, name::TEXT FROM products")

class Row(NamedTuple):
    id: int
    name: int

# error: [column-type-mismatch] "Row.name is int but query column 'name' infers str"
row = SQL[Row]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

class UserModel(BaseModel):
    id: int
    name: int

# error: [column-type-mismatch] "UserModel.name is int but query column 'name' infers str"
model = SQL[UserModel]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

## Schema-based inference

Without casts, column types come from the schema.

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email VARCHAR(255) NOT NULL
);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

```python
from typing import TypedDict
from sqlty import SQL

class Match(TypedDict):
    id: int
    name: str
    email: str

matching = SQL[Match]("--sql\nSELECT id, name, email FROM users")

class User(TypedDict):
    id: str
    name: str
    email: str

# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
q = SQL[User]("--sql\nSELECT id, name, email FROM users")
```

## Composite columns

A column of a composite type is a `tuple` of its fields. When the row type's
field names a row type (a `NamedTuple`, dataclass, `TypedDict` or model), the
composite's fields are checked against it like query columns. Composite fields
can always be NULL.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TYPE point2 AS (x INTEGER, y INTEGER);
CREATE TABLE shapes (id INTEGER PRIMARY KEY, p point2, ps point2[]);
CREATE TYPE seg AS (a point2, b point2);
CREATE TABLE segs (s seg);
```

```python
from typing import NamedTuple, Optional, TypedDict
from sqlty import SQL

class Point(NamedTuple):
    x: int | None
    y: int | None

class Shape(TypedDict):
    id: int
    p: Point | None

class Wrong(NamedTuple):
    x: int
    y: str | None

class BadShape(TypedDict):
    id: int
    p: Wrong | None

class Flat(NamedTuple):
    x: int | None

class FlatShape(TypedDict):
    id: int
    p: Flat | None

class First(TypedDict):
    id: int
    p: None | Wrong

class Wrapped(TypedDict):
    id: int
    p: Optional[Wrong]

ok = SQL[Shape]("--sql\nSELECT id, p FROM shapes")
# error: [column-type-mismatch] "BadShape.p.y is str but composite point2 field 'y' infers int"
# error: [nullable-mismatch] "BadShape.p.x is int but composite point2 field 'x' can be NULL"
bad = SQL[BadShape]("--sql\nSELECT id, p FROM shapes")
# error: [column-count-mismatch] "FlatShape.p has 1 fields but composite point2 has 2 fields"
short = SQL[FlatShape]("--sql\nSELECT id, p FROM shapes")

# `None | Row` and `Optional[Row]` are read like `Row | None`
# error: [column-type-mismatch] "First.p.y is str but composite point2 field 'y' infers int"
# error: [nullable-mismatch] "First.p.x is int but composite point2 field 'x' can be NULL"
first = SQL[First]("--sql\nSELECT id, p FROM shapes")
# error: [column-type-mismatch] "Wrapped.p.y is str but composite point2 field 'y' infers int"
# error: [nullable-mismatch] "Wrapped.p.x is int but composite point2 field 'x' can be NULL"
wrapped = SQL[Wrapped]("--sql\nSELECT id, p FROM shapes")

written = SQL[tuple[int, tuple[int | None, int | None] | None]]("--sql\nSELECT id, p FROM shapes")
```

A class item of `SQL[tuple[...]]` is checked against the composite the same way,
field by field, and can be NULL when the composite column can.

```python
from typing import NamedTuple, Optional
from sqlty import SQL

class Point(NamedTuple):
    x: int | None
    y: int | None

class Wrong(NamedTuple):
    x: int
    y: str | None

class Flat(NamedTuple):
    x: int | None

item = SQL[tuple[int, Point | None]]("--sql\nSELECT id, p FROM shapes")
optional = SQL[tuple[int, Optional[Point]]]("--sql\nSELECT id, p FROM shapes")
# error: [nullable-mismatch] "tuple[int, Point] item 1 is Point but query column 'p' can be NULL"
required = SQL[tuple[int, Point]]("--sql\nSELECT id, p FROM shapes")
# error: [column-type-mismatch] "Wrong.y is str but composite point2 field 'y' infers int"
# error: [nullable-mismatch] "Wrong.x is int but composite point2 field 'x' can be NULL"
bad = SQL[tuple[int, Wrong | None]]("--sql\nSELECT id, p FROM shapes")
# error: [column-count-mismatch] "Flat has 1 fields but composite point2 has 2 fields"
short = SQL[tuple[int, Flat | None]]("--sql\nSELECT id, p FROM shapes")

# a class sqlty cannot read is not compared, but must still admit NULL
# error: [nullable-mismatch] "tuple[int, Missing] item 1 is Missing but query column 'p' can be NULL"
unknown = SQL[tuple[int, Missing]]("--sql\nSELECT id, p FROM shapes")

# a union row, an unread query and an item past the last column are not compared
# error: [unchecked-row-type] "row type tuple[int, Wrong | None] | Point is a union, which sqlty cannot check against the query"
union = SQL[tuple[int, Wrong | None] | Point]("--sql\nSELECT id, p FROM shapes")
# error: [unknown-table] "table `nowhere` is not defined in the schema"
unread = SQL[tuple[int, Wrong | None]]("--sql\nSELECT id, p FROM nowhere")
# error: [narrow-type] "SQL[tuple[int, Wrong | None]] should be SQL[tuple[int]]"
longer = SQL[tuple[int, Wrong | None]]("--sql\nSELECT id FROM shapes")
# error: [row-type-without-rows] "SQL[tuple[int, Wrong | None]] should be SQL: the statement returns no rows"
none = SQL[tuple[int, Wrong | None]]("--sql\nDELETE FROM shapes WHERE id = 1")

class Seg(NamedTuple):
    a: Point | None
    b: Wrong | None

# a composite field of a composite is compared with the class it names
# error: [column-type-mismatch] "Seg.b.y is str but composite point2 field 'y' infers int"
# error: [nullable-mismatch] "Seg.b.x is int but composite point2 field 'x' can be NULL"
nested = SQL[tuple[Seg | None]]("--sql\nSELECT s FROM segs")
```

`list[...]` of a class is compared with an array of composites, as an item of
`SQL[tuple[...]]` or as a field.

```python
from typing import NamedTuple, TypedDict
from sqlty import SQL

class Point(NamedTuple):
    x: int | None
    y: int | None

class Wrong(NamedTuple):
    x: int
    y: str | None

class Shapes(TypedDict):
    ps: list[Wrong] | None

items = SQL[tuple[list[Point] | None]]("--sql\nSELECT ps FROM shapes")
# error: [column-type-mismatch] "Wrong.y is str but composite point2 field 'y' infers int"
# error: [nullable-mismatch] "Wrong.x is int but composite point2 field 'x' can be NULL"
bad = SQL[tuple[list[Wrong] | None]]("--sql\nSELECT ps FROM shapes")
# error: [nullable-mismatch] "tuple[list[Point]] item 0 is list[Point] but query column 'ps' can be NULL"
required = SQL[tuple[list[Point]]]("--sql\nSELECT ps FROM shapes")
# error: [column-type-mismatch] "Shapes.ps.y is str but composite point2 field 'y' infers int"
# error: [nullable-mismatch] "Shapes.ps.x is int but composite point2 field 'x' can be NULL"
field = SQL[Shapes]("--sql\nSELECT ps FROM shapes")

# a list over a single composite, or a class over an array, is the narrow-type fix's
# error: [narrow-type] "SQL[tuple[list[Point] | None]] should be SQL[tuple[tuple[int | None, int | None] | None]]"
flat = SQL[tuple[list[Point] | None]]("--sql\nSELECT p FROM shapes")
# error: [narrow-type] "SQL[tuple[Point | None]] should be SQL[tuple[list[tuple[int | None, int | None]] | None]]"
single = SQL[tuple[Point | None]]("--sql\nSELECT ps FROM shapes")
```

A class imported from another module is checked the same way.

`models.py`:

```python
from typing import NamedTuple

class Wrong(NamedTuple):
    x: int | None
    y: str | None
```

```python
from models import Wrong
from sqlty import SQL

# error: [column-type-mismatch] "Wrong.y is str but composite point2 field 'y' infers int"
bad = SQL[tuple[int, Wrong | None]]("--sql\nSELECT id, p FROM shapes")
```

### A class named in `types`

A class named for the composite in `types` is checked too.

```toml
[tool.sqlty.types]
POINT2 = "models.Wrong"
```

```python
from models import Wrong
from sqlty import SQL

# error: [column-type-mismatch] "Wrong.y is str but composite point2 field 'y' infers int"
bad = SQL[tuple[int, Wrong | None]]("--sql\nSELECT id, p FROM shapes")
# error: [narrow-type] "SQL[tuple[int, Wrong]] should be SQL[tuple[int, Wrong | None]]"
# error: [column-type-mismatch] "Wrong.y is str but composite point2 field 'y' infers int"
required = SQL[tuple[int, Wrong]]("--sql\nSELECT id, p FROM shapes")
```
