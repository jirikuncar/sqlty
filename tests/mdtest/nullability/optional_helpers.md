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
beside `list[T]` for a missing list. A union behind a type alias is not read.

```python
from typing import Annotated, LiteralString, TypedDict

from sqlty import SQL

type Maybe[T] = T | None

class User(TypedDict):
    nickname: str

def fetch_alias[T](query: Annotated[LiteralString, SQL], form: type[T]) -> Maybe[T]: ...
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
fetch_alias("SELECT nickname FROM users", str)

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

`pkg/db.py`:

```python
from typing import Any, LiteralString, overload

async def fetch_value[T](conn: Any, query: LiteralString, return_tp: type[T], /, **params: Any) -> T | None: ...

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
from pkg.db import Db, fetch_overloaded, fetch_strict, fetch_value

async def nickname(conn: Any, db: Db) -> None:
    await fetch_value(conn, "SELECT nickname FROM users", str)
    await fetch_value(conn, "SELECT email FROM users", str)
    await fetch_overloaded(conn, "SELECT nickname FROM users", str)
    await db.fetch_value("SELECT nickname FROM users", str)

    # error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
    await fetch_strict(conn, "SELECT nickname FROM users", str)

    # error: [nullable-mismatch] "row type is str but query column 'nickname' can be NULL"
    await elsewhere.fetch_value(query="SELECT nickname FROM users", return_tp=str)
```
