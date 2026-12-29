# Nullability: helpers that return `T | None`

A helper that returns its row type with `None` gives a NULL value to the caller as `None`.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL, nickname TEXT);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Annotated helpers

```python
import typing as t
from collections.abc import Awaitable
from typing import Annotated, LiteralString, Optional, TypedDict, TypeVar, Union

from sqlty import SQL

U = TypeVar("U")

def union[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...
def reversed_union[T](query: Annotated[LiteralString, SQL], form: type[T]) -> None | T: ...
def longer_union[T](query: Annotated[LiteralString, SQL], form: type[T]) -> int | T | None: ...
def optional(query: Annotated[LiteralString, SQL], form: type[U]) -> Optional[U]: ...
def qualified(query: Annotated[LiteralString, SQL], form: t.Type[U]) -> t.Union[U, None]: ...
def quoted[T](query: Annotated[LiteralString, SQL], form: "type[T]") -> "T | None": ...
def awaited[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Awaitable[T | None]: ...
def listed[T](query: Annotated[LiteralString, SQL], form: type[T]) -> list[T | None]: ...
def maybe_form[T](query: Annotated[LiteralString, SQL], form: type[T] | None = None) -> T | None: ...

union("SELECT nickname FROM users", str)
reversed_union("SELECT nickname FROM users", str)
longer_union("SELECT nickname FROM users", str)
optional("SELECT nickname FROM users", str)
qualified("SELECT nickname FROM users", str)
quoted("SELECT nickname FROM users", str)
awaited("SELECT nickname FROM users", str)
listed("SELECT nickname FROM users", str)
maybe_form("SELECT nickname FROM users", str)
union("SELECT email FROM users", str)
union("SELECT NULL", str)
# error:
```

### Quoted in part, or with metadata

```python
from typing import Annotated, Literal, LiteralString, Optional as Opt

from sqlty import SQL

def part[T](query: Annotated[LiteralString, SQL], form: type[T], default: T) -> tuple[T, "T | None"]: ...
def renamed[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Opt[T]: ...
def metadata[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Annotated[T, "x"] | None: ...
def text[T](query: Annotated[LiteralString, SQL], form: type[T]) -> tuple[T, Literal["T | None"]]: ...
def note[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Annotated[T, "T | None"]: ...

part("SELECT nickname FROM users", str, "")
renamed("SELECT nickname FROM users", str)
metadata("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
text("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
note("SELECT nickname FROM users", str)
```

### A type alias in the return annotation

`pkg/types.py`:

```python
from typing import Optional, TypeVar

V = TypeVar("V")

type Maybe[T] = T | None
type Pair[A, B] = tuple[A, B | None]
Old = Optional[V]
```

`pkg/__init__.py`:

```python
from .types import Maybe as Perhaps
```

```python
from collections.abc import Awaitable, Callable
from typing import Annotated, Literal, LiteralString, Optional, TypeAlias, TypeVar

import pkg.types
from pkg import Perhaps
from pkg.types import Maybe, Old, Pair
from sqlty import SQL

K = TypeVar("K")
U = TypeVar("U")

type Own[T] = T | None
type Chain[T] = Awaitable[Own[T]]
type Same[T] = T
type Nothing = None
class Missing: ...
type Loop[T] = tuple[Loop[T], Loop[T]]
Typed: TypeAlias = Optional[U]
Keyed = dict[K, U | None]
Twice = Optional[U]
Twice = list[U]
Quoted: TypeAlias = "Optional[U]"
Part = Optional["U"]
Noted = Annotated[dict[Literal["K"], U | None], K]
type First[A, B] = A
type Sink[X] = Callable[[X], int]
type Several[*Ts, A] = tuple[A | None, *Ts]

def own[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Own[T]: ...
def chain[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Chain[T]: ...
def same[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Same[T] | Nothing: ...
def typed(query: Annotated[LiteralString, SQL], form: type[U]) -> Typed[U]: ...
def second[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Keyed[int, T]: ...
def imported[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Maybe[T]: ...
def dotted[T](query: Annotated[LiteralString, SQL], form: type[T]) -> pkg.types.Maybe[T]: ...
def exported[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Perhaps[T]: ...
def old[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Old[T]: ...
def last[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Pair[int, T]: ...
def quoted[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Quoted[T]: ...
def part[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Part[T]: ...
def noted[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Noted[T]: ...

own("SELECT nickname FROM users", str)
chain("SELECT nickname FROM users", str)
same("SELECT nickname FROM users", str)
typed("SELECT nickname FROM users", str)
second("SELECT nickname FROM users", str)
imported("SELECT nickname FROM users", str)
dotted("SELECT nickname FROM users", str)
exported("SELECT nickname FROM users", str)
old("SELECT nickname FROM users", str)
last("SELECT nickname FROM users", str)
quoted("SELECT nickname FROM users", str)
part("SELECT nickname FROM users", str)
noted("SELECT nickname FROM users", str)

def first[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Pair[T, int]: ...
def key[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Keyed[T, int]: ...
def alone[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Same[T]: ...
def listed[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Own[list[T]]: ...
def loop[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Loop[T]: ...
def twice[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Twice[T]: ...
def classes[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | Missing: ...
def argument[T](query: Annotated[LiteralString, SQL], form: type[T]) -> tuple[T, Callable[[T | None], T]]: ...
def dropped[T](query: Annotated[LiteralString, SQL], form: type[T]) -> First[T, T | None]: ...
def sunk[T](query: Annotated[LiteralString, SQL], form: type[T]) -> tuple[T, Sink[T | None]]: ...
def several[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Several[int, T]: ...

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
first("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
key("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
alone("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
listed("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
loop("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
twice("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
classes("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
argument("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
dropped("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
sunk("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
several("SELECT nickname FROM users", str)
```

An argument annotated with a generic alias keeps its placeholder nullable.

```python
from typing import Annotated, LiteralString

from sqlty import SQL

type Own[T] = T | None

def fetch[T](query: Annotated[LiteralString, SQL], form: type[T], **params: object) -> T: ...

def larger(value: Own[int]) -> None:
    # error: [nullable-mismatch] "row type is int but query column 'n' can be NULL"
    fetch("SELECT id + %(value)s AS n FROM users", int, value=value)
```

### An alias of a value

```python
from typing import Annotated, LiteralString

from sqlty import SQL

Nickname = str

def fetch_value[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...
def fetch_values[T](query: Annotated[LiteralString, SQL], form: type[T]) -> list[T]: ...

fetch_value("SELECT nickname FROM users", Nickname)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
fetch_values("SELECT nickname FROM users", Nickname)
```

### Other mismatches

The type and the count of the columns are still checked.

```python
from typing import Annotated, LiteralString

from sqlty import SQL

def fetch_value[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...

# error: [column-type-mismatch]
fetch_value("SELECT nickname FROM users", int)

# error: [column-count-mismatch] "str takes 1 column but query returns 2 columns"
fetch_value("SELECT email, nickname FROM users", str)
```

### `None` that is not the value

`None` stands for a missing row of a `tuple[...]` or a class, not for one of its values, and
beside `list[T]` for a missing list.

```python
from typing import Annotated, LiteralString, TypedDict

from sqlty import SQL

class User(TypedDict):
    nickname: str

def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...
def fetch_strict[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T: ...
def fetch_list[T](query: Annotated[LiteralString, SQL], form: type[T]) -> list[T] | None: ...
def fetch_other[T, D](query: Annotated[LiteralString, SQL], form: type[T], default: D) -> tuple[T, D | None]: ...

# error: [nullable-mismatch] "tuple[str] item 0 is str but query column 'nickname' can be NULL"
fetch_one("SELECT nickname FROM users", tuple[str])

# error: [nullable-mismatch] "User.nickname is str but query column 'nickname' can be NULL"
fetch_one("SELECT nickname FROM users", User)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
fetch_strict("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
fetch_list("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
fetch_other("SELECT nickname FROM users", str, 1)
```

### Overloads

Every overload that takes the row type decides; the implementation does not.

```python
from typing import Annotated, Any, Literal, LiteralString, overload

from sqlty import SQL

@overload
def fetch_value(query: Annotated[LiteralString, SQL]) -> Any: ...
@overload
def fetch_value[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...
def fetch_value(query: Annotated[LiteralString, SQL], form: Any = None) -> Any: ...

@overload
def fetch_either[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...
@overload
def fetch_either[T](query: Annotated[LiteralString, SQL], form: type[T], *, strict: Literal[True]) -> T: ...
def fetch_either[T](query: Annotated[LiteralString, SQL], form: type[T], *, strict: bool = False) -> T | None: ...

@overload
def fetch_default(query: Annotated[LiteralString, SQL], form: None = None) -> Any: ...
@overload
def fetch_default[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...
def fetch_default(query: Annotated[LiteralString, SQL], form: Any = None) -> Any: ...

fetch_value("SELECT nickname FROM users", str)
fetch_default("SELECT nickname FROM users", str)

# error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
fetch_either("SELECT nickname FROM users", str)
```

## Registered helpers

```toml
[[tool.sqlty.functions]]
import-path = "pkg.db.fetch_value"
query-param = "query"
return-type-param = "return_tp"

[[tool.sqlty.functions]]
import-path = "pkg.db.fetch_maybe"
query-param = "query"
return-type-param = "return_tp"

[[tool.sqlty.functions]]
import-path = "pkg.db.fetch_unannotated"
query-param = "query"
return-type-param = "return_tp"

[[tool.sqlty.functions]]
import-path = "pkg.db.fetch_strict"
query-param = "query"
return-type-param = "return_tp"

[[tool.sqlty.functions]]
import-path = "pkg.db.fetch_overloaded"
query-param = "query"
return-type-param = "return_tp"

[[tool.sqlty.functions]]
import-path = "pkg.db.Db.fetch_value"
query-param = "query"
return-type-param = "return_tp"

[[tool.sqlty.functions]]
import-path = "elsewhere.fetch_value"
query-param = "query"
return-type-param = "return_tp"
```

`pkg/types.py`:

```python
type Maybe[T] = T | None
```

`pkg/db.py`:

```python
from typing import Any, LiteralString, overload

from .types import Maybe

async def fetch_maybe[T](conn: Any, query: LiteralString, return_tp: type[T], /) -> Maybe[T]: ...

async def fetch_value[T](conn: Any, query: LiteralString, return_tp: type[T], /, **params: Any) -> T | None: ...

async def fetch_unannotated[T](conn: Any, query: LiteralString, return_tp: type[T], /): ...

async def fetch_strict[T](conn: Any, query: LiteralString, return_tp: type[T], /, **params: Any) -> T: ...

@overload
async def fetch_overloaded(conn: Any, query: LiteralString, /) -> Any: ...
@overload
async def fetch_overloaded[T](conn: Any, query: LiteralString, return_tp: type[T], /) -> T | None: ...
async def fetch_overloaded(conn, query, return_tp=None, /): ...

class Db:
    async def fetch_value[T](self, query: LiteralString, return_tp: type[T], /) -> T | None: ...
```

The definition of `elsewhere.fetch_value` is not among the checked files.

```python
from typing import Any

import elsewhere
from pkg.db import Db, fetch_maybe, fetch_overloaded, fetch_strict, fetch_unannotated, fetch_value

async def nickname(conn: Any, db: Db) -> None:
    await fetch_value(conn, "SELECT nickname FROM users", str)
    await fetch_value(conn, "SELECT email FROM users", str)
    await fetch_maybe(conn, "SELECT nickname FROM users", str)
    await fetch_overloaded(conn, "SELECT nickname FROM users", str)
    await db.fetch_value("SELECT nickname FROM users", str)

    # error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
    await fetch_strict(conn, "SELECT nickname FROM users", str)

    # error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
    await fetch_unannotated(conn, "SELECT nickname FROM users", str)

    # error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
    await elsewhere.fetch_value(query="SELECT nickname FROM users", return_tp=str)
```
