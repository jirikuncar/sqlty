# Nullability: lint checks against row types

`nullable-mismatch` reports a row field that is not optional for a column that can be
NULL; `redundant-optional` (opt-in) reports an optional field for a column that cannot be.

## Nullable columns against row types

Unless a section says otherwise, the queries read a `users` table whose `name` can be
NULL and `nick` cannot.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, nick TEXT NOT NULL);
```

### A non-optional field for a nullable column

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int
    name: str
    nick: str

# error: [nullable-mismatch] "User.name is str but query column 'name' can be NULL"
q = SQL[User]("--sql\nSELECT id, name, nick FROM users")
```

### Optional fields, dataclasses, NamedTuples, Pydantic models and helpers

`T | None` and `Optional[T]` fit a nullable column, and also a column that cannot be
NULL: a wider annotation is not an error, only `redundant-optional` reports it.

```python
from dataclasses import dataclass
from typing import Annotated, LiteralString, NamedTuple, Optional, TypedDict

from pydantic import BaseModel

from sqlty import SQL


class Wide(TypedDict):
    id: int | None
    name: Optional[str]
    nick: str | None

q = SQL[Wide]("--sql\nSELECT id, name, nick FROM users")

@dataclass
class User:
    id: int
    name: str

# error: [nullable-mismatch] "User.name is str but query column 'name' can be NULL"
q = SQL[User]("--sql\nSELECT id, name FROM users")

class Row(NamedTuple):
    id: int
    name: str

# error: [nullable-mismatch] "Row.name is str but query column 'name' can be NULL"
q = SQL[Row]("--sql\nSELECT id, name FROM users")

class Model(BaseModel):
    id: int
    name: str

# error: [nullable-mismatch] "Model.name is str but query column 'name' can be NULL"
q = SQL[Model]("--sql\nSELECT id, name FROM users")


# A helper row type.
def fetch[T](query: Annotated[LiteralString, SQL], row: type[T]) -> list[T]:
    raise NotImplementedError


# error: [nullable-mismatch] "tuple[int, str] item 1 is str but query column 'name' can be NULL"
rows = fetch("SELECT id, name FROM users", tuple[int, str])
rows = fetch("SELECT id, name FROM users", tuple[int, str | None])
```

### Outer joins

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL);
```

```python
from typing import TypedDict
from sqlty import SQL

class UserPost(TypedDict):
    name: str
    title: str

# error: [nullable-mismatch] "UserPost.title is str but query column 'title' can be NULL"
q = SQL[UserPost]("--sql\nSELECT u.name, p.title FROM users u LEFT JOIN posts p ON p.user_id = u.id")
```

### Fields typed Any are never reported

```toml
[tool.sqlty.rules]
redundant-optional = "error"
```

```python
from typing import Any, TypedDict
from sqlty import SQL

class User(TypedDict):
    id: Any
    name: Any

q = SQL[User]("--sql\nSELECT id, name FROM users")
# error:
```

### redundant-optional

Strict mode: enable the rule to flag `| None` on columns that cannot be NULL. It stays
off unless enabled.

```toml
[tool.sqlty.rules]
redundant-optional = "warn"
```

```python
from typing import Optional, TypedDict
from sqlty import SQL

class User(TypedDict):
    id: Optional[int]
    name: str | None

# error: [redundant-optional] "User.id is int | None but query column 'id' is never NULL"
q = SQL[User]("--sql\nSELECT id, name FROM users")
```

### Switching nullable-mismatch off

```toml
[tool.sqlty.rules]
nullable-mismatch = "ignore"
```

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int
    name: str

q = SQL[User]("--sql\nSELECT id, name FROM users")
# error:
```

### Lowering the severity of nullable-mismatch

```toml
[tool.sqlty.rules]
nullable-mismatch = "warn"
```

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int
    name: str

# error: [nullable-mismatch] "User.name is str but query column 'name' can be NULL"
q = SQL[User]("--sql\nSELECT id, name FROM users")
```

### A row type shared by queries

`redundant-optional` reports a field only when no query that loads the row type can
return NULL for it.

```toml
[tool.sqlty.rules]
redundant-optional = "error"
```

`schema.sql`:

```sql
CREATE TABLE coupons (id INTEGER PRIMARY KEY, owner_id INTEGER);
```

```python
from typing import Annotated, LiteralString, TypedDict
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...

class Coupon(TypedDict):
    id: int
    owner_id: int | None

class Mine(TypedDict):
    id: int
    owner_id: int | None

mine = fetch_all("SELECT id, owner_id FROM coupons WHERE owner_id = %(owner)s", Coupon)
any_ = fetch_all("SELECT id, owner_id FROM coupons WHERE owner_id = %(owner)s OR owner_id IS NULL", Coupon)
# error: [redundant-optional] "Mine.owner_id is int | None but query column 'owner_id' is never NULL"
only = fetch_all("SELECT id, owner_id FROM coupons WHERE owner_id = %(owner)s", Mine)
```

## Unknown nullability is never reported

Casts with no schema carry no nullability, so they are neither optional nor reported.

```toml
[tool.sqlty]

[tool.sqlty.rules]
redundant-optional = "error"
```

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int
    name: str | None

q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

## A bare NULL is None

A column that is the literal `NULL` is `None` in a row type: a tuple item or a field
typed as anything else is reported, and an optional field fits it.

```toml
[tool.sqlty]
```

```python
from typing import NamedTuple
from sqlty import SQL

class Nothing(NamedTuple):
    x: None

class Maybe(NamedTuple):
    x: int | None

class Number(NamedTuple):
    x: int

a = SQL[tuple[None, int]]("--sql\nSELECT NULL, 1::INTEGER")
b = SQL[Nothing]("--sql\nSELECT NULL AS x")
c = SQL[Maybe]("--sql\nSELECT NULL AS x")
# error: [narrow-type] "SQL[tuple[int]] should be SQL[tuple[None]]"
d = SQL[tuple[int]]("--sql\nSELECT NULL")
# error: [stale-type] "SQL[tuple[int | None]] should be SQL[tuple[None]]"
f = SQL[tuple[int | None]]("--sql\nSELECT NULL")
# error: [nullable-mismatch] "Number.x is int but query column 'x' can be NULL"
e = SQL[Number]("--sql\nSELECT NULL AS x")
```

## Parameters follow the argument at the call site

A placeholder echoed into the result can be NULL, since a caller may bind `None`.
A helper call that passes a value whose type excludes `None` makes it non-null
for that call; `None`, an optional or an unknown argument keeps it nullable. The driver
calls here return tuples, which `tuple-rows` would report.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
tuple-rows = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```python
from typing import Annotated, LiteralString, TypedDict
from sqlty import SQL

def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T], /, **params: object) -> T: ...

class Doc(TypedDict):
    id: int
    key: str

class Row(TypedDict):
    key: str
    doc: Doc

def lookup(maybe: str | None) -> None:
    ok = fetch_one("SELECT %(key)s::TEXT AS key, jsonb_build_object('id', u.id, 'key', %(key)s::TEXT) AS doc FROM users u", Row, key="x")
    # error: [json-shape-mismatch] "Row.doc is Doc but query column 'doc' builds JSON that does not fit: doc.key can be null but is declared str"
    # error: [nullable-mismatch] "Row.key is str but query column 'key' can be NULL"
    none = fetch_one("SELECT %(key)s::TEXT AS key, jsonb_build_object('id', u.id, 'key', %(key)s::TEXT) AS doc FROM users u", Row, key=None)
    # error: [json-shape-mismatch] "Row.doc is Doc but query column 'doc' builds JSON that does not fit: doc.key can be null but is declared str"
    # error: [nullable-mismatch] "Row.key is str but query column 'key' can be NULL"
    optional = fetch_one("SELECT %(key)s::TEXT AS key, jsonb_build_object('id', u.id, 'key', %(key)s::TEXT) AS doc FROM users u", Row, key=maybe)
```

### JSON members

A bound argument is non-null inside the JSON a query builds too, and a query that binds
one elsewhere keeps its JSON shape.

```python
from typing import Annotated, LiteralString, TypedDict
from sqlty import SQL

def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T], /, **params: object) -> T: ...

class Doc(TypedDict):
    key: str

class Row(TypedDict):
    doc: Doc
    keys: list[str]

class Ids(TypedDict):
    doc: dict[str, int]
    ids: list[int]

def lookup(maybe: str | None) -> None:
    bound = fetch_one("SELECT jsonb_build_object('key', %(key)s::TEXT) AS doc, jsonb_build_array(%(key)s::TEXT) AS keys FROM users u", Row, key="x")
    # error: [json-shape-mismatch] "Row.doc is Doc but query column 'doc' builds JSON that does not fit: doc.key can be null but is declared str"
    # error: [json-shape-mismatch] "Row.keys is list[str] but query column 'keys' builds JSON that does not fit: keys[] can be null but is declared str"
    optional = fetch_one("SELECT jsonb_build_object('key', %(key)s::TEXT) AS doc, jsonb_build_array(%(key)s::TEXT) AS keys FROM users u", Row, key=maybe)
    ids = fetch_one("SELECT jsonb_build_object('id', u.id) AS doc, jsonb_build_array(u.id) AS ids FROM users u WHERE u.name = %(name)s", Ids, name="x")
```

### From `P` of `SQL[R, P]` and the driver call

`P` of `SQL[R, P]` states what the query is bound to, and so do the arguments of the
driver call that runs a `SQL[R]` query.

```python
from typing import NamedTuple, TypedDict

import psycopg

from sqlty import SQL

class Row(NamedTuple):
    key: str

class Key(TypedDict):
    key: str

class MaybeKey(TypedDict):
    key: str | None

a = SQL[Row, Key]("--sql\nSELECT %(key)s::TEXT AS key FROM users")
b = SQL[Row, tuple[str]]("--sql\nSELECT %s::TEXT AS key FROM users")
# error: [nullable-mismatch] "Row.key is str but query column 'key' can be NULL"
c = SQL[Row, MaybeKey]("--sql\nSELECT %(key)s::TEXT AS key FROM users")

def run(conn: psycopg.Connection, key: str, maybe: str | None) -> None:
    conn.execute(SQL[Row]("--sql\nSELECT %(key)s::TEXT AS key FROM users"), {"key": key})
    # error: [nullable-mismatch] "Row.key is str but query column 'key' can be NULL"
    conn.execute(SQL[Row]("--sql\nSELECT %(key)s::TEXT AS key FROM users"), {"key": maybe})
```

### Constants

A name bound once to a literal, with or without `Final`, has the literal's type, and so
does a constant imported from a checked module, also one bound to another constant. A
call result and a parameter of unknown type keep the placeholder nullable.

```toml
[[tool.sqlty.functions]]
import-path = "db.fetch_all"
query-param = "query"
return-type-param = "row"
```

`db.py`:

```python
from typing import Any

def fetch_all[T](query: str, row: type[T], /, **params: Any) -> list[T]: ...
```

`limits.py`:

```python
LIMIT = "x"
ALIAS = LIMIT
```

```python
from typing import Final, NamedTuple

import limits
from db import fetch_all
from limits import LIMIT

DEFAULT = "x"
FINAL: Final = "x"

class Row(NamedTuple):
    key: str

def run(key) -> None:
    fetch_all("SELECT %(key)s::TEXT AS key FROM users", Row, key=DEFAULT)
    fetch_all("SELECT %(key)s::TEXT AS key FROM users", Row, key=FINAL)
    fetch_all("SELECT %(key)s::TEXT AS key FROM users", Row, key=LIMIT)
    fetch_all("SELECT %(key)s::TEXT AS key FROM users", Row, key=limits.LIMIT)
    fetch_all("SELECT %(key)s::TEXT AS key FROM users", Row, key=limits.ALIAS)
    # error: [nullable-mismatch] "Row.key is str but query column 'key' can be NULL"
    fetch_all("SELECT %(key)s::TEXT AS key FROM users", Row, key=input())
    # error: [nullable-mismatch] "Row.key is str but query column 'key' can be NULL"
    fetch_all("SELECT %(key)s::TEXT AS key FROM users", Row, key=key)
```

### A column an INSERT writes from a parameter

A column an `INSERT` writes from a placeholder the call binds to a value that excludes
`None` is not NULL in the rows `RETURNING` gives back, as with a literal. A `BEFORE
INSERT` row trigger may change the row, so it keeps the column nullable.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[[tool.sqlty.functions]]
import-path = "db.fetch_all"
query-param = "query"
return-type-param = "row"
```

`schema.sql`:

```sql
CREATE TABLE items (id integer PRIMARY KEY, owner_id integer, label text);
CREATE TABLE logged (id integer PRIMARY KEY, owner_id integer);
CREATE FUNCTION stamp() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RETURN NEW; END $$;
CREATE TRIGGER stamp BEFORE INSERT ON logged FOR EACH ROW EXECUTE FUNCTION stamp();
```

`db.py`:

```python
from typing import Any

def fetch_all[T](query: str, row: type[T], /, **params: Any) -> list[T]: ...
```

```python
from typing import NamedTuple

from db import fetch_all

class Row(NamedTuple):
    id: int
    owner_id: int

def insert(owner_id: int, maybe: int | None) -> None:
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=owner_id)
    fetch_all("INSERT INTO items (id, owner_id) SELECT 1, %(owner_id)s RETURNING id, owner_id", Row, owner_id=owner_id)
    fetch_all(
        "WITH i AS (INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id)"
        " SELECT id, owner_id FROM i",
        Row,
        owner_id=owner_id,
    )
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=maybe)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO logged (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=owner_id)
```

#### SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from typing import NamedTuple

from db import fetch_all

class Row(NamedTuple):
    id: int
    owner_id: int

def insert(owner_id: int, maybe: int | None) -> None:
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=owner_id)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=maybe)
```

### An annotation that excludes `None`

An argument is non-null when its annotation excludes `None`, also where sqlty has no type
to compare with the parameter's: a container, a `Literal`, an enum or another class it can
resolve, and a union or alias of these.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[[tool.sqlty.functions]]
import-path = "db.fetch_all"
query-param = "query"
return-type-param = "row"
```

`schema.sql`:

```sql
CREATE TABLE users (id uuid PRIMARY KEY, flags text[] NOT NULL);
```

`db.py`:

```python
from typing import Any

def fetch_all[T](query: str, row: type[T], /, **params: Any) -> list[T]: ...
```

`kinds.py`:

```python
Scopes = list[str]
MaybeScopes = list[str] | None
```

```python
import collections.abc
import typing as t
from collections.abc import Sequence
from enum import Enum
from typing import Annotated, Literal, NamedTuple, NewType, Union

import kinds
from db import fetch_all
from kinds import Scopes

class Color(Enum):
    RED = "red"

class Row(NamedTuple):
    ok: bool

again = 1
again = 2
Names = list[str]
Listed = NewType("Listed", list[str])

def containers(a: list[str], b: tuple[str, ...], c: "list[str]", d: Sequence[str], e: t.Sequence[str], f: collections.abc.Set[str], g: Annotated[list[str], "again"], h: Sequence) -> None:
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=b)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=c)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=d)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=e)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=f)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=g)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=h)

def named(a: Names, b: Listed, c: Scopes, d: kinds.Scopes, e: list[str] | set[str], f: Union[list[str], Sequence[str]]) -> None:
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=b)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=c)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=d)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=e)
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=f)

def values(a: Literal["x", "y"], b: Color, c: dict[str, int], d: Literal["x"] | Color) -> None:
    fetch_all("SELECT %(v)s::text = 'x' AS ok FROM users", Row, v=a)
    fetch_all("SELECT %(v)s::text = 'x' AS ok FROM users", Row, v=b)
    fetch_all("SELECT %(v)s::text = 'x' AS ok FROM users", Row, v=c)
    fetch_all("SELECT %(v)s::text = 'x' AS ok FROM users", Row, v=d)

def around(x: str) -> None:
    def inside(a: Literal["x"]) -> None:
        fetch_all("SELECT %(v)s::text = 'x' AS ok FROM users", Row, v=a)

def variable() -> None:
    names: list[str] = ["a", *"bc"]
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=names)
```

Every other annotation keeps it nullable, and so does a name bound again.

```python
import typing as t
from collections.abc import Hashable, Sequence
from typing import Any, Literal, NamedTuple, Optional, Protocol, Union

import kinds
from db import fetch_all
from missing import Unknown

class Row(NamedTuple):
    ok: bool

class Sized(Protocol):
    def __bool__(self) -> bool: ...

Maybe = Sequence[str] | None

def optional(a: list[str] | None, b: Optional[list[str]], c: Union[list[str], None], d: "list[str] | None", e: Maybe, f: kinds.MaybeScopes, g: Literal["x", None], h: Sequence[str] | None) -> None:
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=b)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=c)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=d)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=e)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=f)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=g)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=h)

def unknown[T](a: Any, b: object, c: T, d: Sized, e: Hashable, f: Unknown, g: list[str] | Unknown, h: t.Any, i: "not a type", j, k: Row, l: Union[()], m: t.Never) -> None:
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=b)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=c)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=d)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=e)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=f)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=g)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=h)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=i)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=j)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=k)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=l)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=m)

def rebound(a: list[str], b: list[str], c: list[str], rows: list[None]) -> None:
    a = None
    for b in rows:
        pass
    (c := None)
    d = None
    d: list[str] = []
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=b)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=c)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=d)

def unpacked(a: list[str]) -> None:
    a, n = None, 0
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a)

def comprehension(a: list[str], rows: list[None]) -> None:
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    [fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a) for a in rows]

def lambdas(a: list[str]) -> None:
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    (lambda a: fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a))(None)

def closure(a: list[str]) -> None:
    def clear() -> None:
        nonlocal a
        a = None
    clear()
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a)

def default(a: list[str] = None) -> None:
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a)

def known_default(a: int = None, b: int = 1) -> None:
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT %(v)s::int > 1 AS ok", Row, v=a)
    fetch_all("SELECT %(v)s::int > 1 AS ok", Row, v=b)

def hidden() -> None:
    Sequence = Optional
    a: Sequence[str] = None
    b: "Sequence[str]" = None
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=a)
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=b)

names: list[str] = []
for names in [None]:
    pass

def module_level() -> None:
    # error: [nullable-mismatch] "Row.ok is bool but query column 'ok' can be NULL"
    fetch_all("SELECT NOT flags <@ %(v)s::text[] AS ok FROM users", Row, v=names)
```

#### JSON and the driver call

```python
from typing import Any, NamedTuple, TypedDict

import psycopg

from db import fetch_all
from sqlty import SQL

class Ok(NamedTuple):
    ok: bool

class Doc(TypedDict):
    names: list[str]

class Row(NamedTuple):
    doc: Doc

class Flags(NamedTuple):
    flags: list[str]

def run(conn: psycopg.Connection[Any], names: list[str], maybe: list[str] | None) -> None:
    fetch_all("SELECT jsonb_build_object('names', %(v)s::text[]) AS doc FROM users", Row, v=names)
    fetch_all("SELECT %(v)s::text[] AS flags FROM users", Flags, v=names)
    conn.execute(SQL[Ok]("--sql\nSELECT NOT flags <@ %(v)s::text[] AS ok FROM users"), {"v": names})
    conn.execute(SQL[Ok]("--sql\nSELECT NOT flags <@ %s::text[] AS ok FROM users"), (names,))
    # error: [nullable-mismatch] "Ok.ok is bool but query column 'ok' can be NULL"
    conn.execute(SQL[Ok]("--sql\nSELECT NOT flags <@ %s::text[] AS ok FROM users"), (maybe,))
```

### A name bound again in a comprehension, a `lambda` or a nested function

A comprehension or a `lambda` that binds the name of a parameter hides it: inside, the value
can be `None`; outside, the parameter keeps its type.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[[tool.sqlty.functions]]
import-path = "db.fetch_all"
query-param = "query"
return-type-param = "row"
```

`schema.sql`:

```sql
CREATE TABLE users (id int PRIMARY KEY);
```

`db.py`:

```python
from typing import Any

def fetch_all[T](query: str, row: type[T], /, **params: Any) -> list[T]: ...
```

`settings.py`:

```python
imported: int | None = None
```

```python
from typing import NamedTuple

from db import fetch_all

class Row(NamedTuple):
    n: int

def comprehensions(v: int, values: list[int | None]) -> None:
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    [fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for v in values]
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    {len(fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)) for _, v in enumerate(values)}
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    {0: fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for v in values}
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    list(fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for v in values)
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    [0 for v in values if fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)]
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    [row for v in values for row in fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)]
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    [[fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for _ in values] for v in values]
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    [lambda: fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for v in values]
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def lambdas(v: int) -> None:
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    (lambda v: fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v))(None)
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    (lambda *v: fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v))(None)
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    (lambda v: [fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for _ in v])(None)
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def outside(v: int, values: list[int | None]) -> None:
    [v for v in fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)]
    [fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for other in values]
    [v for v in [fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for other in values]]
    (lambda v=fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v): v)()
    (lambda other: fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v))(None)
```

An assignment to a `nonlocal` name binds the name of the function that owns it, for every
function that reads it.

```python
from typing import NamedTuple

from db import fetch_all

class Row(NamedTuple):
    n: int

def cleared(v: int) -> None:
    def clear() -> None:
        nonlocal v
        v = None
    clear()
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def two_levels(v: int) -> None:
    def middle() -> None:
        nonlocal v
        def clear() -> None:
            nonlocal v
            for v in [None]:
                pass
        clear()
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    middle()
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def own_name(v: int) -> None:
    def middle(v: int) -> None:
        def clear() -> None:
            nonlocal v
            v = None
        clear()
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    middle(v)
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def variadic(v: int) -> None:
    def middle(*v: int) -> None:
        def clear() -> None:
            nonlocal v
            v = None
        clear()
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    middle(v)
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def late() -> None:
    def clear() -> None:
        nonlocal v
        v = None
    v = 1
    clear()
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def unchanged(v: int, w: int) -> None:
    def count() -> None:
        nonlocal v, w
        v = 1
        fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    count()
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=w)

def shadowed(v: int) -> None:
    def inner() -> None:
        v = None
    inner()
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

v: int | None = None

def class_body(v: int) -> None:
    class Holder:
        nonlocal v
        rows = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
        v = 2
```

An assignment to a `global` name binds the module's, for every function that reads it. A
function that declares the name `global` reads the module's, not that of a function around it.

```python
from typing import NamedTuple

from db import fetch_all
from settings import imported

class Row(NamedTuple):
    n: int

v: int = 1
kept: int = 1
names: list[int] = []

def clear() -> None:
    global v, imported
    v = None
    imported = 1

def reset() -> None:
    global kept, unbound
    kept = 2
    unbound = 3
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=kept)

def read() -> None:
    clear()
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=kept)
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=unbound)
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=imported)

def own_name(v: int) -> None:
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    def module_name() -> None:
        global v
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
        def nested() -> None:
            # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
            fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

# error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
```

A name assigned from another name keeps the type both have, whatever later binds the other.

```python
from collections.abc import Sequence
from typing import NamedTuple

from db import fetch_all

class Row(NamedTuple):
    n: int

limit: int = 1
plain = 1
names: list[int] = []
cleared: int = 1
defaulted: int = 1
stale: int = 1
listed: list[int] = []

def configure(value: int, items: Sequence[int]) -> None:
    global limit, plain, names, fresh
    limit = value
    plain = value
    names = items
    fresh = items

def clear(value: int | None, default: int = None, items: list[int] | None = None) -> None:
    global cleared, defaulted, listed
    cleared = value
    defaulted = default
    listed = items

def reuse(value: int) -> None:
    global stale
    for _ in range(2):
        stale = value
        value = None

def read() -> None:
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=limit)
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=plain)
    fetch_all("SELECT cardinality(%(v)s::int[]) AS n FROM users", Row, v=names)
    fetch_all("SELECT cardinality(%(v)s::int[]) AS n FROM users", Row, v=fresh)
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=cleared)
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=defaulted)
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=stale)
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT cardinality(%(v)s::int[]) AS n FROM users", Row, v=listed)

def local(v: int, w: int, items: list[int]) -> None:
    v = w
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    copied = items
    fetch_all("SELECT cardinality(%(v)s::int[]) AS n FROM users", Row, v=copied)
    copied = copied
    a = w
    b = a
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=b)

def chained(v: int) -> None:
    for _ in range(3):
        a = v
        b = a
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=b)
        v = None

def outer(v: int) -> None:
    def replace(w: int) -> None:
        nonlocal v
        v = w
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def swapped(v: list[int], w: list[int]) -> None:
    v = w
    w = v
    fetch_all("SELECT cardinality(%(v)s::int[]) AS n FROM users", Row, v=v)

class Mode: ...

def own_class(mode: Mode) -> None:
    class Mode: ...
    chosen = mode
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=chosen)

def generic[T](value: T) -> None:
    chosen = value
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=chosen)
```

A module name that a loop, an import or an unpacking binds as well has no known type.

```python
from typing import NamedTuple

from db import fetch_all

class Row(NamedTuple):
    n: int

default_ids: list[int] = [1]
ids = default_ids
try:
    from settings import ids
except ImportError:
    pass
# error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
fetch_all("SELECT cardinality(%(v)s::int[]) AS n FROM users", Row, v=ids)

one: int = 1
looped = one
for looped in (None,):
    pass
# error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=looped)

source: int = 1
for source in (None,):
    pass
taken = source
again = taken
# error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=again)

unpacked, rest = None, 1
unpacked = unpacked
# error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=unpacked)

key = one
key, rest = "x,y".split(",")
fetch_all("SELECT id AS n FROM users WHERE id::text = %(v)s", Row, v=key)
```

```python
from typing import NamedTuple

from db import *
from db import fetch_all

class Row(NamedTuple):
    n: int

def configure(items: list[int]) -> None:
    global ids
    ids = items

def read() -> None:
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_all("SELECT cardinality(%(v)s::int[]) AS n FROM users", Row, v=ids)
```

A module that declares its own name `global` changes nothing.

```python
from typing import NamedTuple

from db import fetch_all

class Row(NamedTuple):
    n: int

global v
v = 1
fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
w = None
# error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=w)
```

### An argument in a class body, a default or a decorator

A class body reads the names it binds, which its methods, `lambda`s and comprehensions do
not see. Python evaluates a default, a decorator and a base class outside the function or
class they belong to, and the first iterable of a comprehension outside the comprehension.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[[tool.sqlty.functions]]
import-path = "db.fetch_all"
query-param = "query"
return-type-param = "row"
```

`schema.sql`:

```sql
CREATE TABLE users (id int PRIMARY KEY);
```

`db.py`:

```python
from typing import Any

def fetch_all[T](query: str, row: type[T], /, **params: Any) -> list[T]: ...
```

```python
from typing import NamedTuple

from db import fetch_all

class Row(NamedTuple):
    n: int

def class_body(v: int) -> None:
    class Holder:
        v = None
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        rows = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        first = [0 for _ in fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)]
        rest = [fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for _ in range(2)]
        later = lambda: fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
        class Inner:
            rows = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
            nested = [fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for _ in range(2)]
        def method(self) -> None:
            fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def class_type(v: int | None) -> None:
    class Holder:
        v: int = 1
        rows = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        rest = {fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)[0] for _ in range(2)}
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        pairs = {0: fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v) for _ in range(2) if v}
        def method(self, w: int = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)[0].n) -> None: ...

def default(v: int | None) -> None:
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    def inner(v: int = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)[0].n) -> None: ...
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    def keyword(*, v: int = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)[0].n) -> None: ...
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    @wraps(fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v))
    def decorated(v: int) -> None: ...
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    class Holder(base(fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v))):
        v: int = 1

def known(v: int) -> None:
    def inner(v: int | None = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)[0].n) -> None: ...
```

A name the class body binds only later is still the module's, even inside a function that
binds it, also in the value it is bound to.

```python
from contextlib import nullcontext
from typing import NamedTuple

from db import fetch_all

class Row(NamedTuple):
    n: int

v: int = 1
w: int | None = None

class Same:
    v = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    after = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)

def inside(v: int | None, w: int) -> None:
    class Later:
        rows = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
        for v in fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v):
            # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
            fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    class Managed:
        with nullcontext(fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)) as v:
            # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
            fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
    class Declared:
        v: int
        rows = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        other = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=w)
        w: int = 1
        again = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=w)
    class Unbound:
        # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
        rows = fetch_all("SELECT %(v)s::int AS n FROM users", Row, v=v)
```

### A `NewType` argument

An argument annotated with a `NewType`, or a constant made by one, has the type of its
supertype, so it excludes `None` as that does, whether the `NewType` is defined in the
module, through another `NewType`, or imported from a checked module. A function of the module named `NewType`
is not `typing.NewType`. An argument annotated with a type alias has the type the alias
stands for.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[[tool.sqlty.functions]]
import-path = "db.fetch_all"
query-param = "query"
return-type-param = "row"
```

`schema.sql`:

```sql
CREATE TABLE items (id integer PRIMARY KEY, owner_id integer, ref uuid);
```

`db.py`:

```python
from typing import Any

def fetch_all[T](query: str, row: type[T], /, **params: Any) -> list[T]: ...
```

`ids.py`:

```python
from typing import NewType
from uuid import UUID

OwnerId = NewType("OwnerId", int)
ChainId = NewType("ChainId", OwnerId)
Ref = NewType("Ref", UUID)
ADMIN = OwnerId(1)
```

```python
import typing as t
from typing import NamedTuple, NewType, Optional, TypeAlias
from uuid import UUID

import ids
from db import fetch_all
from ids import ADMIN, ChainId, OwnerId, Ref

LocalId = NewType("LocalId", int)
ChildId = NewType("ChildId", LocalId)
Spelled = t.NewType("Spelled", int)

def NotNewType(name: str, tp: object) -> object: ...

Fake = NotNewType("Fake", int)

class Row(NamedTuple):
    id: int
    owner_id: int

class RefRow(NamedTuple):
    ref: UUID

def insert(local: LocalId, child: ChildId, spelled: Spelled, imported: OwnerId, chained: ChainId, dotted: ids.OwnerId, fake: Fake) -> None:
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=local)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=child)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=spelled)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=imported)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=chained)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=dotted)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=LocalId(1))
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=ADMIN)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=fake)

def coalesce(local: LocalId, imported: OwnerId, ref: Ref) -> None:
    fetch_all("SELECT id, coalesce(owner_id, %(owner_id)s) AS owner_id FROM items", Row, owner_id=local)
    fetch_all("SELECT id, coalesce(owner_id, %(owner_id)s) AS owner_id FROM items", Row, owner_id=imported)
    fetch_all("SELECT coalesce(ref, %(ref)s) AS ref FROM items", RefRow, ref=ref)
    # error: [param-type-mismatch] "parameter 'ref' expects uuid.UUID, got int"
    fetch_all("SELECT coalesce(ref, %(ref)s) AS ref FROM items", RefRow, ref=imported)

# An argument annotated with a type alias has the type the alias stands for.
UserId = int
Typed: TypeAlias = int
type Stated = int
Maybe = int | None
Older = Optional[int]
Wrapped = NewType("Wrapped", UserId)

def aliased(user: UserId, typed: Typed, stated: Stated, wrapped: Wrapped, maybe: Maybe, older: Older) -> None:
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=user)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=typed)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=stated)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=wrapped)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=maybe)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=older)
```

#### What is not a `NewType`

A name that is not bound once to a `NewType` call, or one made of itself, keeps the
argument of unknown type, as does an imported one the module binds again. A `NewType` of
`list[int]` has no type to compare with the parameter's, but excludes `None`.

`kinds.py`:

```python
from typing import NewType

from ids import OwnerId as Base

Listed = NewType("Listed", list[int])
Base = None
Over = NewType("Over", Base)
```

```python
from typing import NamedTuple, NewType

import ids
import kinds
from db import fetch_all
from ids import OwnerId as Rebound

Plain = 5
Twice = NewType("Twice", int)
Twice = NewType("Twice", int)
Keyword = NewType("Keyword", tp=int)
Loop = NewType("Loop", Loop)
Rebound = NewType("Rebound", str)
ids = None

class Row(NamedTuple):
    id: int
    owner_id: int

def insert(plain: Plain, twice: Twice, keyword: Keyword, loop: Loop, listed: kinds.Listed, rebound: Rebound, shadowed: ids.OwnerId, over: kinds.Over) -> None:
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=plain)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=twice)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=keyword)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=loop)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=listed)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=rebound)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=shadowed)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=over)
```

#### Bound again anywhere

A `NewType`, or the `NewType` it is made with, that its module binds again anywhere, in a
block or a class around the argument, by an assignment, import, definition, `except` or
`match`, keeps the argument of unknown type, as Python may see the other binding.

`decoy.py`:

```python
from typing import NewType

def NewType(name, tp):
    return tp | None

Id = NewType("Id", int)
```

`blocks.py`:

```python
import sys
from typing import NewType

if sys.platform == "win32":
    from decoy import NewType

Id = NewType("Id", int)
```

`defined.py`:

```python
import sys
from typing import NewType

Id = NewType("Id", int)
Caught = NewType("Caught", int)
Matched = NewType("Matched", int)
if sys.platform == "win32":
    def Id(value): return None
try:
    pass
except Exception as Caught:
    pass
match sys.argv:
    case [Matched]:
        pass
```

```python
import sys
from typing import NamedTuple, NewType

import blocks
import decoy
import defined
from db import fetch_all

Branch = NewType("Branch", int)
if sys.platform == "win32":
    Branch = int | None
Member = NewType("Member", int)

class Row(NamedTuple):
    id: int
    owner_id: int

class Holder:
    Member = int | None

    def insert(self, member: Member) -> None:
        # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
        fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=member)

def insert(branch: Branch, decoyed: decoy.Id, block: blocks.Id, defined: defined.Id, caught: defined.Caught, matched: defined.Matched) -> None:
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=branch)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=decoyed)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=block)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=defined)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=caught)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=matched)
```

#### Bound in a function, through `global` or a star import

A function that binds the name of the annotation, by `global` from another function, an
import, `for`, `with`, `def`, `class`, `except`, `match` or `:=`, and a star import that
may bind it, keep the argument of unknown type too.

`star.py`:

```python
Starred = int | None
```

```python
from typing import NamedTuple, NewType

from db import fetch_all

Starred = NewType("Starred", int)

from star import *

class Row(NamedTuple):
    id: int
    owner_id: int

def insert(starred: Starred) -> None:
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=starred)
```

```python
from typing import NamedTuple, NewType

from db import fetch_all

Id = NewType("Id", int)
Kept = NewType("Kept", int)

class Row(NamedTuple):
    id: int
    owner_id: int

def reset() -> None:
    global Id
    Id = int | None

def insert(rebound: Id) -> None:
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=rebound)

def imported() -> None:
    from decimal import Decimal as Kept
    x: Kept = Kept(1)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=x)

def looped(items: list[int]) -> None:
    for Kept in items:
        pass
    x: Kept = Kept(1)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=x)

def managed(manager: object) -> None:
    with manager as Kept:
        pass
    x: Kept = Kept(1)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=x)

def defined() -> None:
    def Kept(value: int) -> None: ...
    x: Kept = Kept(1)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=x)

def classed() -> None:
    class Kept: ...
    x: Kept = Kept()
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=x)

def walrus(value: object) -> None:
    if (Kept := value):
        pass
    x: Kept = Kept(1)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=x)

def caught() -> None:
    try:
        pass
    except Exception as Kept:
        pass
    x: Kept = Kept(1)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=x)

def matched(value: object) -> None:
    match value:
        case [Kept]:
            pass
    x: Kept = Kept(1)
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=x)

def kept(x: Kept) -> None:
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=x)
```

#### Not bound again

Importing what a name already holds, in `try` and `except` or as another submodule of a
package, does not bind it again, nor does the `else` of `if TYPE_CHECKING`, which type
checkers skip. An annotation of a parameter is read around its function, so a parameter
named as the annotation's module does not hide it; a type parameter does.

`pkg/__init__.py`:

```python
```

`pkg/a.py`:

```python
import typing
from typing import NewType

OwnerId = NewType("OwnerId", int)
if typing.TYPE_CHECKING:
    pass
else:
    OwnerId = int
```

`pkg/b.py`:

```python
import os
import os.path

B = 1
```

```python
import uuid
from typing import TYPE_CHECKING, NamedTuple

import pkg.a
import pkg.b
from db import fetch_all

try:
    from typing import NewType
except ImportError:
    from typing_extensions import NewType

if TYPE_CHECKING:
    from ids import OwnerId
else:
    OwnerId = int

Tried = NewType("Tried", int)
Low = High = Tried(0)

class Row(NamedTuple):
    id: int
    owner_id: int

class RefRow(NamedTuple):
    ref: uuid.UUID

def insert(tried: Tried, dotted: pkg.a.OwnerId, checked: OwnerId) -> None:
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=tried)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=dotted)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=checked)
    fetch_all("INSERT INTO items (id, owner_id) VALUES (1, %(owner_id)s) RETURNING id, owner_id", Row, owner_id=pkg.b.B)

def named(uuid: uuid.UUID) -> None:
    # error: [param-type-mismatch] "parameter 'owner_id' expects int, got uuid.UUID"
    fetch_all("SELECT id, owner_id FROM items WHERE owner_id = %(owner_id)s", Row, owner_id=uuid)

def generic[Tried](tried: Tried) -> None:
    fetch_all("SELECT ref FROM items WHERE ref = %(ref)s", RefRow, ref=tried)
```

#### Driver calls and t-strings

```toml
[tool.sqlty]
python-version = "3.14"
```

T-strings parse from Python 3.14 (`r[hosts.python.versions]`, syntax row).

The arguments of a driver call and the fields of a t-string are read the same way,
constants imported from checked modules included.

```python
from typing import NamedTuple

import psycopg

from ids import ADMIN, OwnerId
from sqlty import SQL

class Row(NamedTuple):
    owner_id: int

def run(conn: psycopg.Connection, owner_id: OwnerId, maybe: OwnerId | None) -> None:
    conn.execute(SQL[Row]("--sql\nSELECT coalesce(owner_id, %(owner_id)s) AS owner_id FROM items"), {"owner_id": owner_id})
    # error: [nullable-mismatch] "Row.owner_id is int but query column 'owner_id' can be NULL"
    conn.execute(SQL[Row]("--sql\nSELECT coalesce(owner_id, %(owner_id)s) AS owner_id FROM items"), {"owner_id": maybe})
    conn.execute(SQL[Row]("--sql\nSELECT coalesce(owner_id, %(owner_id)s) AS owner_id FROM items"), {"owner_id": ADMIN})
    # error: [param-type-mismatch] "parameter 1 expects uuid.UUID, got int"
    conn.execute(SQL[Row](t"--sql\nSELECT owner_id FROM items WHERE ref = {owner_id}"))
    # error: [param-type-mismatch] "parameter 1 expects uuid.UUID, got int"
    conn.execute(SQL[Row](t"--sql\nSELECT owner_id FROM items WHERE ref = {ADMIN}"))
    conn.execute(SQL[Row](t"--sql\nSELECT owner_id FROM items WHERE ref = {maybe}"))
```

## Placeholders inside literals

A `%s` inside a string literal is text, not an argument: binding the arguments leaves it.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```python
from typing import Annotated, Literal, LiteralString, TypedDict
from sqlty import SQL

def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T], /, *params: object) -> T: ...

class Tagged(TypedDict):
    tag: Literal["%s"]
    name: str

# error:
tagged = fetch_one("SELECT '%s' AS tag, name FROM users WHERE id = %s", Tagged, 1)
```

An argument counted for a `%s` in a comment shifts those after it, so none makes a column
non-null.

```python
from typing import Annotated, LiteralString, TypedDict
from sqlty import SQL

def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T], /, *params: object) -> T: ...

class Row(TypedDict):
    n: int

def commented(a: int, b: int | None) -> None:
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    # error: [nullable-mismatch] "Row.n is int but query column 'n' can be NULL"
    fetch_one("SELECT -- %s\n %s::int AS n", Row, a, b)
```

## Arguments outside the columns

An argument that only filters rows leaves a nullable column nullable, and one written
into the returned row makes that column non-null.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
```

```python
from typing import Annotated, LiteralString, TypedDict
from sqlty import SQL

def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T], /, **params: object) -> T: ...

class Named(TypedDict):
    name: str

class Renamed(TypedDict):
    id: int
    name: str

def lookup(name: str) -> None:
    # error: [nullable-mismatch] "Named.name is str but query column 'name' can be NULL"
    named = fetch_one("SELECT name FROM users WHERE id = %(id)s", Named, id=1)
    renamed = fetch_one("UPDATE users SET name = %(name)s WHERE id = %(id)s RETURNING id, name", Renamed, name=name, id=1)
```
