# t-string queries

`SQLTemplate[T](t"...")` is checked like `SQL[T]("...")`; each field is a
parameter.

T-strings parse from Python 3.14 (`r[hosts.python.versions]`, syntax row), so the file is read at 3.14.

```toml
[tool.sqlty]
python-version = "3.14"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

## stale-type and row types

```python
from typing import TypedDict
from sqlty import SQLTemplate

class User(TypedDict):
    id: str
    name: str

user_id = 1
# error: [narrow-type] "SQLTemplate[tuple[str]] should be SQLTemplate[tuple[int]]"
a = SQLTemplate[tuple[str]](t"--sql\nSELECT id FROM users WHERE id = {user_id}")
# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
b = SQLTemplate[User](t"--sql\nSELECT id, name FROM users WHERE id = {user_id}")
c = SQLTemplate[tuple[int, str]](t"--sql\nSELECT id, name FROM users WHERE id = {user_id}")
```

## check --fix

```python
from sqlty import SQLTemplate

user_id = 1
q = SQLTemplate[tuple[str]](t"--sql\nSELECT id FROM users WHERE id = {user_id}")
# fixed: from sqlty import SQLTemplate
# fixed:
# fixed: user_id = 1
# fixed: q = SQLTemplate[tuple[int]](t"--sql\nSELECT id FROM users WHERE id = {user_id}")
```

## Fields that exclude `None`

A field is non-null when its value is, as the argument of a call is. `rewrite` writes the
same type ([rewrite](../rewrite/templates.md)).

`ids.py`:

```python
from typing import NewType

UserId = NewType("UserId", int)
ADMIN = UserId(1)
```

```python
from typing import NamedTuple

from ids import ADMIN, UserId
from sqlty import SQLTemplate

class Row(NamedTuple):
    n: int

def required(n: int, ids: list[int], user_id: UserId, unknown, one: int, other: int | None) -> None:
    SQLTemplate[tuple[int]](t"--sql\nSELECT {n}::int AS n")
    SQLTemplate[tuple[list[int]]](t"--sql\nSELECT {ids}::int[] AS ids")
    SQLTemplate[tuple[int]](t"--sql\nSELECT {user_id}::int AS n")
    SQLTemplate[tuple[int, int]](t"--sql\nSELECT {ADMIN}::int AS n, {1}::int AS m")
    SQLTemplate[Row](t"--sql\nSELECT {n}::int AS n")
    SQLTemplate[tuple[int]](t"--sql\n"
        t"SELECT {n}::int AS n WHERE '%' <> {'{'}")
    # error: [stale-type] "SQLTemplate[tuple[int | None]] should be SQLTemplate[tuple[int]]"
    SQLTemplate[tuple[int | None]](t"--sql\nSELECT {n}::int AS n")
    # error: [narrow-type] "SQLTemplate[tuple[int, int]] should be SQLTemplate[tuple[int, int | None]]"
    SQLTemplate[tuple[int, int]](t"--sql\nSELECT {one}::int AS n, {other}::int AS m")
    # error: [narrow-type] "SQLTemplate[tuple[int]] should be SQLTemplate[tuple[int | None]]"
    SQLTemplate[tuple[int]](t"--sql\nSELECT {unknown}::int AS n")

def optional(n: int | None) -> None:
    # error: [narrow-type] "SQLTemplate[tuple[int]] should be SQLTemplate[tuple[int | None]]"
    SQLTemplate[tuple[int]](t"--sql\nSELECT {n}::int AS n")
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    SQLTemplate[Row](t"--sql\nSELECT {n}::int AS n")
    # error: [narrow-type] "SQLTemplate[tuple[None]] should be SQLTemplate[tuple[int | None]]"
    SQLTemplate[tuple[None]](t"--sql\nSELECT {None}::int AS n")
```

A `:q` field splices a query with fields of its own, so no field of the t-string is read.

```python
import psycopg
from sqlty import SQLTemplate

limit = 1
some = t"id < {limit}"

def spliced(n: int) -> None:
    # error: [narrow-type] "SQLTemplate[tuple[int]] should be SQLTemplate[tuple[int | None]]"
    SQLTemplate[tuple[int]](t"--sql\nSELECT {n}::int AS n FROM users WHERE {some:q}")
    # error: [tstring-skipped]
    SQLTemplate[tuple[int]](t"--sql\nSELECT {n}::int AS n FROM users ORDER BY {'id':i}")
    # error: [narrow-type] "SQLTemplate[tuple[int]] should be SQLTemplate[tuple[int | None]]"
    SQLTemplate[tuple[int]](t"--sql\nSELECT {n}::int AS n FROM users LIMIT {limit:l}")
```

A field in a comment or a quoted string has no placeholder, so no field of the t-string is
read.

```python
from sqlty import SQLTemplate

def commented(a: int, b: int | None) -> None:
    # error: [param-count-mismatch]
    SQLTemplate[tuple[int | None]](t"--sql\nSELECT -- {a}\n {b}::int AS n")
    # error: [param-count-mismatch]
    SQLTemplate[tuple[str, int | None]](t"--sql\nSELECT '{a}' AS s, {b}::int AS n")
```

## check --fix of fields that exclude `None`

A fix that moves the t-strings below it keeps their fields.

```python
from sqlty import SQLTemplate

def required(n: int) -> None:
    SQLTemplate[tuple[str, str]](t"--sql\nSELECT {n}::int AS n, {n}::int AS m")
    t"--sql\nSELECT {n}::int AS n"

def optional(n: int | None) -> None:
    SQLTemplate[tuple[int]](t"--sql\nSELECT {n}::int AS n")
    t"--sql\nSELECT {n}::int AS n"
# fixed: from sqlty import SQLTemplate
# fixed:
# fixed: def required(n: int) -> None:
# fixed:     SQLTemplate[tuple[int, int]](t"--sql\nSELECT {n}::int AS n, {n}::int AS m")
# fixed:     SQLTemplate[tuple[int]](t"--sql\nSELECT {n}::int AS n")
# fixed:
# fixed: def optional(n: int | None) -> None:
# fixed:     SQLTemplate[tuple[int | None]](t"--sql\nSELECT {n}::int AS n")
# fixed:     SQLTemplate[tuple[int | None]](t"--sql\nSELECT {n}::int AS n")
```
