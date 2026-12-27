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

## Aliases that repeat or refer to themselves

An alias is resolved once, however often it is named. In a recursive alias, a reference to
itself inside `list[...]` or `dict[...]` is `Any`. A plain class as a tuple item is unknown.

```toml
[tool.sqlty]
dialect = "postgres"
```

```python
from typing import NamedTuple

from sqlty import SQL

type A0 = int
type A1 = A0 | A0
type A2 = A1 | A1
type A3 = A2 | A2
type A4 = A3 | A3
type A5 = A4 | A4
type A6 = A5 | A5
type A7 = A6 | A6
type A8 = A7 | A7
type A9 = A8 | A8
type A10 = A9 | A9
type A11 = A10 | A10
type A12 = A11 | A11
type A13 = A12 | A12
type A14 = A13 | A13
type A15 = A14 | A14
type A16 = A15 | A15
type A17 = A16 | A16
type A18 = A17 | A17
type A19 = A18 | A18
type A20 = A19 | A19
type A21 = A20 | A20
type A22 = A21 | A21
type A23 = A22 | A22
type A24 = A23 | A23
type A25 = A24 | A24
type A26 = A25 | A25
type A27 = A26 | A26
type A28 = A27 | A27
type A29 = A28 | A28
type A30 = A29 | A29
type A31 = A30 | A30
type A32 = A31 | A31

type Nested = list[Same]
type Same = Nested
type Loop = Back | int
type Back = Loop
type Repeated = tuple[A32]
type Lists = tuple[Nested]
type Unknown = tuple[Loop]

class Email(str): ...

type Mail = tuple[Email]

class Row(NamedTuple):
    id: A32

class ListRow(NamedTuple):
    id: Same

a = SQL[Repeated]("--sql\nSELECT 1::INTEGER AS id")
# error: [column-type-mismatch] "Repeated item 0 is A32 but query column 'id' infers str"
b = SQL[Repeated]("--sql\nSELECT 'x'::TEXT AS id")
# error: [column-type-mismatch] "Row.id is A32 but query column 'id' infers str"
c = SQL[Row]("--sql\nSELECT 'x'::TEXT AS id")
# error: [column-type-mismatch] "Lists item 0 is Nested but query column 'id' infers str"
d = SQL[Lists]("--sql\nSELECT 'x'::TEXT AS id")
# error: [column-type-mismatch] "ListRow.id is Same but query column 'id' infers str"
e = SQL[ListRow]("--sql\nSELECT 'x'::TEXT AS id")
f = SQL[Unknown]("--sql\nSELECT 'x'::TEXT AS id")
g = SQL[Mail]("--sql\nSELECT 1::INTEGER AS id")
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
