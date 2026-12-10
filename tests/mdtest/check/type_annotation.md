# Type Annotation Checks

The row type of `SQL[Row]` is compared with the query columns: binary columns, disabled rules,
functional and protocol rows, forward references, and optional and unchecked row types.

## Row types

`BYTEA` and `BLOB` columns are `bytes`, checked like any other type. The functional forms of
`TypedDict` and `NamedTuple` are checked like the class forms.

A `Protocol` says which attributes a row has, not how it is built: rows from
a row factory such as psycopg's `namedtuple_row` satisfy it. Columns are
matched to attributes by name, and the query may return more columns than the
protocol lists.

A row type spelled as a string, as a forward reference to a class defined
later, is checked as the type it names. A single value is never a row, whether a builtin or a
standard library class such as `Decimal`.

An optional row type reports the `None` and checks the rest as the row type. A `None` between
other members, or one of a `Union` of several, is no `optional-row`: the row type is a union,
`unchecked-row-type`.

```python
import datetime
import typing
import uuid
from collections.abc import Set
from decimal import Decimal
from ipaddress import IPv4Address
from typing import Annotated, NamedTuple, Optional, Protocol, TypeAlias, TypedDict, Union
from sqlty import SQL, SQLTemplate

class File(TypedDict):
    data: int

class Blob(NamedTuple):
    data: str

class Raw(TypedDict):
    data: bytes

R = TypedDict("R", {"a": str})
N = NamedTuple("N", [("a", str)])
P = typing.NamedTuple("P", (("a", int), ("b", str)))
Partial = TypedDict("Partial", {"a": int, "b": str}, total=False)

class Child(R):
    b: int

class Named(Protocol):
    id: int
    name: str

class Pair(NamedTuple):
    id: int
    name: str

class A(TypedDict):
    id: int

class B(NamedTuple):
    id: str

type Row = A | B
Old: TypeAlias = Union[A, B]
type Tagged = Annotated[A, "x"]
type One = A
type MaybeA = A | None

# Binary columns are bytes:
# error: [column-type-mismatch] "File.data is int but query column 'data' infers bytes"
bin1 = SQL[File]("--sql\nSELECT 'x'::BYTEA AS data")
# error: [column-type-mismatch] "Blob.data is str but query column 'data' infers bytes"
bin2 = SQL[Blob]("--sql\nSELECT 'x'::BYTEA AS data")
bin3 = SQL[Raw]("--sql\nSELECT 'x'::BYTEA AS data")

# Functional forms:
# error: [column-type-mismatch] "R.a is str but query column 'a' infers int"
fn1 = SQL[R]("--sql\nSELECT a::INTEGER AS a")
# error: [column-type-mismatch] "N.a is str but query column 'a' infers int"
fn2 = SQL[N]("--sql\nSELECT a::INTEGER AS a")
# error: [column-count-mismatch] "P has 2 fields but query returns 1 columns"
fn3 = SQL[P]("--sql\nSELECT a::INTEGER AS a")
fn4 = SQL[P]("--sql\nSELECT 1::INTEGER AS a, 'x'::TEXT AS b")
fn5 = SQL[Partial]("--sql\nSELECT 1::INTEGER AS a")
# error: [column-type-mismatch] "Child.b is int but query column 'b' infers str"
fn6 = SQL[Child]("--sql\nSELECT 'x'::TEXT AS a, 'y'::TEXT AS b")

# Protocol rows:
pr1 = SQL[Named]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name, 2::INTEGER AS extra")
# error: [column-type-mismatch] "Named.id is int but query column 'id' infers str"
pr2 = SQL[Named]("--sql\nSELECT 'x'::TEXT AS id, 'x'::TEXT AS name")
# error: [column-count-mismatch] "Named has 2 required attributes but query returns 1 columns"
pr3 = SQL[Named]("--sql\nSELECT 1::INTEGER AS id")
# error: [typeddict-key-mismatch] "Named.name is required but missing from query"
pr4 = SQL[Named]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS title")

# Forward references, to `User`, defined at the end:
# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
fw1 = SQL["User"]("--sql\nSELECT 1::INTEGER AS id")
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
fw2 = SQL["tuple[str]"]("--sql\nSELECT 1::INTEGER")

# A single value is never a row:
# error: [narrow-type] "SQL[int] should be SQL[tuple[int]]: a row is never a single value"
one1 = SQL[int]("--sql\nSELECT count(*)::INTEGER FROM users")
one2 = SQL[int]("--sql\nSELECT $1")
# error: [narrow-type] "SQL[Decimal] should be SQL[tuple[str]]: a row is never a single value"
one3 = SQL[Decimal]("--sql\nSELECT 'x'::TEXT")
# error: [narrow-type] "SQL[Decimal] should be SQL[tuple[Decimal | None]]: a row is never a single value"
one4 = SQL[Decimal]("--sql\nSELECT sum(1.5::NUMERIC) FROM users")
# error: [narrow-type] "SQL[datetime.date] should be SQL[tuple[str]]: a row is never a single value"
one5 = SQL[datetime.date]("--sql\nSELECT 'x'::TEXT")
# error: [narrow-type] "SQL[uuid.UUID] should be SQL[tuple[uuid.UUID]]: a row is never a single value"
one6 = SQL[uuid.UUID]("--sql\nSELECT gen_random_uuid()")
# error: [narrow-type] "SQL[IPv4Address] should be SQL[tuple[str]]: a row is never a single value"
one7 = SQL[IPv4Address]("--sql\nSELECT 'x'::TEXT")
# error: [narrow-type] "SQL[Set[int]] should be SQL[tuple[int]]: a row is never a single value"
one8 = SQL[Set[int]]("--sql\nSELECT 1::INTEGER")

# Optional row types:
# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
# error: [optional-row] "SQL[User | None] should be SQL[User]: a row is never None"
op1 = SQL[User | None]("--sql\nSELECT id::INTEGER FROM users")
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
# error: [optional-row] "SQL[None | tuple[str]] should be SQL[tuple[str]]: a row is never None"
op2 = SQL[None | tuple[str]]("--sql\nSELECT id::INTEGER FROM users")
# error: [optional-row] "SQL[typing.Optional[tuple[int]]] should be SQL[tuple[int]]: a row is never None"
op3 = SQL[typing.Optional[tuple[int]]]("--sql\nSELECT id::INTEGER FROM users")
# error: [optional-row] "SQL[Union[Pair, None]] should be SQL[Pair]: a row is never None"
op4 = SQL[Union[Pair, None]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error: [optional-row] "SQL[Pair | None] should be SQL[Pair]: a row is never None"
op5 = SQL["Pair | None"]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error: [optional-row] "SQLTemplate[tuple[int] | None] should be SQLTemplate[tuple[int]]: a row is never None"
op6 = SQLTemplate[tuple[int] | None](t"--sql\nSELECT id::INTEGER FROM users")
# error: [narrow-type] "SQL[int] should be SQL[tuple[int]]: a row is never a single value"
# error: [optional-row] "SQL[int | None] should be SQL[int]: a row is never None"
op7 = SQL[int | None]("--sql\nSELECT id::INTEGER FROM users")

# Not a single `None` member:
# error: [unchecked-row-type] "row type Pair | None | tuple[int] is a union, which sqlty cannot check against the query"
nn1 = SQL[Pair | None | tuple[int]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error: [unchecked-row-type] "row type Union[Pair, tuple[int], None] is a union, which sqlty cannot check against the query"
nn2 = SQL[Union[Pair, tuple[int], None]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
nn3 = SQL[None]("--sql\nSELECT id::INTEGER FROM users")
# error: [unchecked-row-type] "row type None | None is a union, which sqlty cannot check against the query"
nn4 = SQL[None | None]("--sql\nSELECT id::INTEGER FROM users")
# error: [unchecked-row-type] "row type Optional[Pair] | tuple[int] is a union, which sqlty cannot check against the query"
nn5 = SQL[Optional[Pair] | tuple[int]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error: [unchecked-row-type] "row type Union[None, Pair] | tuple[int] is a union, which sqlty cannot check against the query"
nn6 = SQL[Union[None, Pair] | tuple[int]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

# Unchecked row types:
# error: [unchecked-row-type] "row type A | B is a union, which sqlty cannot check against the query"
un1 = SQL[A | B]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type typing.Union[A, B] is a union, which sqlty cannot check against the query"
un2 = SQL[typing.Union[A, B]]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type Row is a union, which sqlty cannot check against the query"
un3 = SQL[Row]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type Old is a union, which sqlty cannot check against the query"
un4 = SQL[Old]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type Annotated[B, "x"] is Annotated, which sqlty cannot check against the query"
un5 = SQL[Annotated[B, "x"]]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type Tagged is Annotated, which sqlty cannot check against the query"
un6 = SQL[Tagged]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
un7 = SQL[tuple[int] | tuple[str]]("--sql\nSELECT id::INTEGER FROM t")
# error: [optional-row] "SQL[A | B | None] should be SQL[A | B]: a row is never None"
# error: [unchecked-row-type] "row type A | B is a union, which sqlty cannot check against the query"
un8 = SQL[A | B | None]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type A | B is a union, which sqlty cannot check against the query"
un9 = SQLTemplate[A | B](t"--sql\nSELECT id::INTEGER FROM t")
un10 = SQL[One]("--sql\nSELECT id::INTEGER FROM t")
un11 = SQL[typing.Any]("--sql\nSELECT id::INTEGER FROM t")
un12 = SQL[Annotated[typing.Any, "dynamic"]]("--sql\nSELECT id::INTEGER FROM t")
# error: [narrow-type] "SQL[int | str] should be SQL[tuple[int]]: a row is never a single value"
un13 = SQL[int | str]("--sql\nSELECT id::INTEGER FROM t")
un14 = SQL[MaybeA]("--sql\nSELECT id::INTEGER FROM t")

class User(TypedDict):
    id: str
```

## Equivalent spellings and stale annotations

`Optional[X]`, `Union[X, None]` and `None | X` are the `X | None` sqlty writes, and `tuple[X, ...]`
is stale whenever the query has a fixed number of columns. A name a module imports is the qualified name sqlty infers: `Decimal`
after `from decimal import Decimal` is `decimal.Decimal`, and a fix writes it `Decimal`. `datetime`
fields match their columns imported by name or as a module attribute.

```python
import decimal as d
from datetime import date as day
from datetime import datetime
from decimal import Decimal
from typing import Literal, Optional, TypedDict, Union
from uuid import UUID

from sqlty import SQL

# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
stale = SQL[tuple[str]]("--sql\nSELECT id::INTEGER FROM t")
correct = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM t")

a = SQL[tuple[Optional[int]]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
b = SQL[tuple[Union[int, None]]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
c = SQL[tuple[None | int]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
e = SQL[tuple[Optional[Literal["a", "b"]]]]("--sql\nSELECT NULLIF('a', 'b')")
# error: [narrow-type] "SQL[tuple[Optional[str]]] should be SQL[tuple[int | None]]"
f = SQL[tuple[Optional[str]]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
# error: [stale-type] "SQL[tuple[int, ...]] should be SQL[tuple[int]]"
g = SQL[tuple[int, ...]]("--sql\nSELECT 1::INTEGER")
# error: [stale-type] "SQL[tuple[int, ...]] should be SQL[tuple[int, int]]"
h = SQL[tuple[int, ...]]("--sql\nSELECT 1::INTEGER, 2::INTEGER")

i = SQL[tuple[Decimal]]("--sql\nSELECT 1::NUMERIC")
j = SQL[tuple[d.Decimal]]("--sql\nSELECT 1::NUMERIC")
k = SQL[tuple[UUID, day | None]]("--sql\nSELECT gen_random_uuid(), NULLIF(CURRENT_DATE, CURRENT_DATE)")
# error: [stale-type] "SQL[tuple[Decimal | None]] should be SQL[tuple[Decimal]]"
l = SQL[tuple[Decimal | None]]("--sql\nSELECT 1::NUMERIC")
# error: [narrow-type] "SQL[tuple[UUID]] should be SQL[tuple[Decimal]]"
m = SQL[tuple[UUID]]("--sql\nSELECT 1::NUMERIC")

class EventAt(TypedDict):
    id: int
    created_at: datetime

n = SQL[EventAt]("--sql\nSELECT id::INTEGER, created_at::TIMESTAMP FROM events")
```

```python
from decimal import Decimal

# error: [stale-type] "SQL[tuple[Decimal | None]] should be SQL[tuple[Decimal]]"
a = SQL[tuple[Decimal | None]]("--sql\nSELECT 1::NUMERIC")
# fixed: from decimal import Decimal
# fixed:
# fixed: a = SQL[tuple[Decimal]]("--sql\nSELECT 1::NUMERIC")
```

## Count mismatch rule disabled — no error

```toml
[tool.sqlty.rules]
column-count-mismatch = "ignore"
```

```python
from typing import NamedTuple
from sqlty import SQL

class User(NamedTuple):
    id: int

q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

## Type mismatch rule disabled — no error

```toml
[tool.sqlty.rules]
column-type-mismatch = "ignore"
```

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: str
    name: str

q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

## Name mismatch when count also mismatches — count reported first

Count mismatch takes priority over name/type checks.

```toml
[tool.sqlty.rules]
column-count-mismatch = "error"
column-type-mismatch = "error"
```

```python
from typing import TypedDict
from sqlty import SQL

class Row(TypedDict):
    wrong_name: str

# error: [column-count-mismatch] "Row has 1 fields but query returns 2 columns"
q = SQL[Row]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

## Optional row types - fix

```python
from typing import Optional
from sqlty import SQL

a = SQL["tuple[int] | None"]("--sql\nSELECT id::INTEGER FROM users")
b = SQL[Optional[tuple[int]]]("--sql\nSELECT id::INTEGER FROM users")
c = SQL[None | tuple[str]]("--sql\nSELECT id::INTEGER FROM users")
# fixed: from typing import Optional
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL["tuple[int]"]("--sql\nSELECT id::INTEGER FROM users")
# fixed: b = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# fixed: c = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
```

## Unchecked row types

```python
import typing
from typing import Annotated, NamedTuple, TypeAlias, TypedDict, Union
from sqlty import SQL, SQLTemplate

class A(TypedDict):
    id: int

class B(NamedTuple):
    id: str

type Row = A | B
Old: TypeAlias = Union[A, B]
type Tagged = Annotated[A, "x"]
type One = A
type MaybeA = A | None

# error: [unchecked-row-type] "row type A | B is a union, which sqlty cannot check against the query"
a = SQL[A | B]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type typing.Union[A, B] is a union, which sqlty cannot check against the query"
b = SQL[typing.Union[A, B]]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type Row is a union, which sqlty cannot check against the query"
c = SQL[Row]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type Old is a union, which sqlty cannot check against the query"
d = SQL[Old]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type Annotated[B, "x"] is Annotated, which sqlty cannot check against the query"
e = SQL[Annotated[B, "x"]]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type Tagged is Annotated, which sqlty cannot check against the query"
f = SQL[Tagged]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
g = SQL[tuple[int] | tuple[str]]("--sql\nSELECT id::INTEGER FROM t")
# error: [optional-row] "SQL[A | B | None] should be SQL[A | B]: a row is never None"
# error: [unchecked-row-type] "row type A | B is a union, which sqlty cannot check against the query"
h = SQL[A | B | None]("--sql\nSELECT id::INTEGER FROM t")
# error: [unchecked-row-type] "row type A | B is a union, which sqlty cannot check against the query"
i = SQLTemplate[A | B](t"--sql\nSELECT id::INTEGER FROM t")
j = SQL[One]("--sql\nSELECT id::INTEGER FROM t")
k = SQL[typing.Any]("--sql\nSELECT id::INTEGER FROM t")
l = SQL[Annotated[typing.Any, "dynamic"]]("--sql\nSELECT id::INTEGER FROM t")
# error: [narrow-type] "SQL[int | str] should be SQL[tuple[int]]: a row is never a single value"
m = SQL[int | str]("--sql\nSELECT id::INTEGER FROM t")
n = SQL[MaybeA]("--sql\nSELECT id::INTEGER FROM t")
```

## Unchecked row types - rule disabled

```toml
[tool.sqlty.rules]
unchecked-row-type = "ignore"
```

```python
from typing import TypedDict
from sqlty import SQL

class A(TypedDict):
    id: int

class B(TypedDict):
    id: str

type Row = A | B

# error:
a = SQL[A | B]("--sql\nSELECT id::INTEGER FROM t")
b = SQL[Row]("--sql\nSELECT id::INTEGER FROM t")
```
