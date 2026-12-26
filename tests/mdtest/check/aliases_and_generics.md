# Row types through aliases and generics

A row type named through a module-level alias is checked as what it names, and
a generic class with its type arguments applied.

## Aliases and generics

`type Row = ...`, `Row: TypeAlias = ...` and `Row = tuple[...]` all count, and so
does an alias of a row class. The parameters of `class Row[V]` or of a
`Generic[T]` base take the arguments.

```python
from dataclasses import dataclass
from typing import Generic, NewType, TypeAlias, TypedDict, TypeVar

from sqlty import SQL

type Pair = tuple[int, str]
Single: TypeAlias = tuple[int]
Plain = tuple[int, str]
Many = tuple[int, ...]

# error: [column-type-mismatch] "Pair item 1 is str but query column 'int4' infers int"
a = SQL[Pair]("--sql\nSELECT 1::INTEGER, 2::INTEGER")
b = SQL[Pair]("--sql\nSELECT 1::INTEGER, 'x'::TEXT")
# error: [column-count-mismatch] "Single has 1 items but query returns 2 columns"
c = SQL[Single]("--sql\nSELECT 1::INTEGER, 2::INTEGER")
# error: [column-type-mismatch] "Plain item 0 is int but query column 'text' infers str"
d = SQL[Plain]("--sql\nSELECT 'x'::TEXT, 'y'::TEXT")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `nope`: add a `WHERE`, or `WHERE true` to mean it"
# error: [row-type-without-rows] "SQL[Pair] should be SQL: the statement returns no rows"
e = SQL[Pair]("--sql\nDELETE FROM nope")
f = SQL[Many]("--sql\nSELECT 'x'::TEXT")

Name = NewType("Name", str)
type Named = tuple[Name]

g = SQL[Named]("--sql\nSELECT 'x'::TEXT")
# error: [column-type-mismatch] "Named item 0 is Name but query column 'int4' infers int"
h = SQL[Named]("--sql\nSELECT 1::INTEGER")

class User(TypedDict):
    id: int

Alias = User
type Other = Alias

# error: [column-type-mismatch] "User.id is int but query column 'id' infers str"
q = SQL[Other]("--sql\nSELECT 'x'::TEXT AS id")

T = TypeVar("T")
U = TypeVar("U")

class Row[V](TypedDict):
    id: V
    tags: list[V]

class Old(TypedDict, Generic[T]):
    id: T

class Two(TypedDict, Generic[T, U]):
    id: T
    name: U

class Flat(TypedDict):
    id: int

@dataclass
class Box[V]:
    value: V | None

# error: [column-type-mismatch] "Row[int].id is int but query column 'id' infers str"
g = SQL[Row[int]]("--sql\nSELECT 'x'::TEXT AS id, ARRAY[1]::INTEGER[] AS tags")
h = SQL[Row[str]]("--sql\nSELECT 'x'::TEXT AS id, ARRAY['a']::TEXT[] AS tags")
# error: [column-type-mismatch] "Old[int].id is int but query column 'id' infers str"
i = SQL[Old[int]]("--sql\nSELECT 'x'::TEXT AS id")
# error: [column-type-mismatch] "Box[int].value is int but query column 'value' infers str"
j = SQL[Box[int]]("--sql\nSELECT 'x'::TEXT AS value")
# error: [column-type-mismatch] "Two[int, str].id is int but query column 'id' infers str"
k = SQL[Two[int, str]]("--sql\nSELECT 'x'::TEXT AS id, 'y'::TEXT AS name")
l = SQL[Row[int, str]]("--sql\nSELECT 'x'::TEXT AS id")
m = SQL[Flat[int]]("--sql\nSELECT 'x'::TEXT AS id")
```

## Aliases passed to a helper

```toml
[tool.sqlty]
dialect = "postgres"
```

```python
from typing import Annotated

from sqlty import SQL

def fetch[T](query: Annotated[str, SQL], row: type[T]) -> list[T]: ...

type Pair = tuple[int, str]

# error: [column-type-mismatch] "Pair item 1 is str but query column 'int4' infers int"
rows = fetch("SELECT 1::INTEGER, 2::INTEGER", Pair)
```
