# Typed parameters

`SQL[R, P]`: `check` reads `R` as the row type, and `params-type-mismatch` compares `P`
with the parameters of the query.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL, born DATE);
```

## A row type with parameters

The row type is read as it is without parameters. A literal percent sign beside a bound
parameter is not a parameter, and a subscript may span lines.

```python
from typing import TypedDict

from sqlty import SQL


class ById(TypedDict):
    id: int


class User(TypedDict):
    id: str


class Row(TypedDict):
    n: int
    pct: str


a = SQL[tuple[str], tuple[int]]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [column-count-mismatch] "User has 1 fields but query returns 2 columns"
b = SQL[User, ById]("--sql\nSELECT id, name FROM users WHERE id = %(id)s")
c = SQL[Row, tuple[int]]("--sql\nSELECT %s::INTEGER AS n, '100%%'::TEXT AS pct")
d = SQL[
    tuple[str],
    tuple[int],
]("--sql\nSELECT name FROM users WHERE id = %s")
```

A stale row type is fixed, its parameters kept:

```python
from sqlty import SQL

# error: [narrow-type] "SQL[tuple[int]] should be SQL[tuple[str]]"
q = SQL[tuple[int], tuple[()]]("--sql\nSELECT name FROM users")
# fixed: from sqlty import SQL
# fixed:
# fixed: q = SQL[tuple[str], tuple[()]]("--sql\nSELECT name FROM users")
```

## `params-type-mismatch`

### The shape of `P`

A tuple takes as many items as the query has parameters, `NoParams` none, and named parameters
a `TypedDict` whose keys are the names. A `NoParams` of your own is a TypedDict. A name bound
twice is not an alias, nor is one a function or class binds where `P` is spelled.

```python
from typing import NotRequired, TypedDict

from sqlty import SQL, NoParams


class ById(TypedDict):
    id: int


class Wrong(TypedDict):
    user_id: int


class Optional(TypedDict):
    id: NotRequired[int]


# error: [params-type-mismatch] "tuple[int, int] has 2 items but the query has 1 parameter"
a = SQL[tuple[str], tuple[int, int]]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "tuple[()] has 0 items but the query has 1 parameter"
b = SQL[tuple[str], tuple[()]]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "tuple[int] has 1 item but the query has 0 parameters"
c = SQL[tuple[str], tuple[int]]("--sql\nSELECT name FROM users")
# error: [params-type-mismatch] "NoParams takes none but the query has 1 parameter"
d = SQL[tuple[str], NoParams]("--sql\nSELECT name FROM users WHERE id = %s")
e = SQL[tuple[str], NoParams]("--sql\nSELECT name FROM users")
# error: [params-type-mismatch] "tuple[int] is a tuple but the query takes named parameters"
f = SQL[tuple[str], tuple[int]]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# error: [params-type-mismatch] "ById is a TypedDict but the query takes positional parameters"
g = SQL[tuple[str], ById]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "Wrong has no key for query parameter 'id'"
# error: [params-type-mismatch] "Wrong.user_id is not a query parameter"
h = SQL[tuple[str], Wrong]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# error: [params-type-mismatch] "Optional.id is not required but query parameter 'id' is"
i = SQL[tuple[str], Optional]("--sql\nSELECT name FROM users WHERE id = %(id)s")

# A name bound twice is not an alias.
T = tuple[int]
T = tuple[int, int]

Pair = tuple[int, int]
if T:
    Pair = tuple[int]

Wide = tuple[int, int]


def run() -> None:
    Wide = tuple[int]
    w = SQL[tuple[str], Wide]("--sql\nSELECT name FROM users WHERE id = %s")


class Queries:
    Wide = tuple[int]
    w = SQL[tuple[str], Wide]("--sql\nSELECT name FROM users WHERE id = %s")


bt_q = SQL[tuple[str], T]("--sql\nSELECT name FROM users WHERE id = %s")
bt_p = SQL[tuple[str], Pair]("--sql\nSELECT name FROM users WHERE id = %s")
```

### Item types and unions

`P` is judged as `param-type-mismatch` judges a value passed for it: `None` only for a
parameter stored in a `NOT NULL` column, and a `str` for anything, since the server
coerces text. `typing.Any`, a cast parameter, a type narrower than the query takes, and a `P`
written by `rewrite` are not reported. Each member of a union `P` must fit the query: a type
checker accepts any one of them.

```python
import datetime
import typing
from typing import Optional, TypedDict, Union

from sqlty import SQL, NoParams


class NewUser(TypedDict):
    id: int | None
    name: str
    born: datetime.date | None


class ById(TypedDict):
    id: int


class IdOnly(TypedDict):
    id: int


# error: [params-type-mismatch] "tuple[datetime.date] item 1 is datetime.date but query parameter 1 expects int"
q = SQL[tuple[str], tuple[datetime.date]]("--sql\nSELECT name FROM users WHERE id = %s")
r = SQL[tuple[str], tuple[Optional[int], str]]("--sql\nSELECT name FROM users WHERE id = %s AND name = %s")
# error: [params-type-mismatch] "NewUser.id is int | None but query parameter 'id' is not nullable"
new = SQL[tuple[int], NewUser]("--sql\nINSERT INTO users (id, name, born) VALUES (%(id)s, %(name)s, %(born)s) RETURNING id")
s = SQL[tuple[str], tuple[typing.Any]]("--sql\nSELECT name FROM users WHERE id = %s")
t = SQL[tuple[str], tuple[bytes]]("--sql\nSELECT name FROM users WHERE id = %s::INTEGER")
u = SQL[tuple[str], ById]("--sql\nSELECT name FROM users WHERE id = %(id)s")
v = SQL[tuple[str], tuple[int | None, str]]("--sql\nSELECT name FROM users WHERE id = %s OR name = %s")
w = SQL[tuple[str], typing.Any]("--sql\nSELECT name FROM users WHERE id = %s")
x = SQL[tuple[str], IdOnly]("--sql\nSELECT name FROM users WHERE id = %(id)s")

# A union is checked member by member.
type Params = tuple[bytes] | tuple[int]

# error: [params-type-mismatch] "tuple[bytes] item 1 is bytes but query parameter 1 expects int"
u_a = SQL[tuple[str], tuple[bytes] | tuple[int]]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "tuple[int, int] has 2 items but the query has 1 parameter"
u_b = SQL[tuple[str], Union[tuple[int], tuple[int, int]]]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "ById is a TypedDict but the query takes positional parameters"
u_c = SQL[tuple[str], tuple[int] | ById]("--sql\nSELECT name FROM users WHERE id = %s")
u_d = SQL[tuple[str], tuple[int] | tuple[str]]("--sql\nSELECT name FROM users WHERE id = %s")
u_e = SQL[tuple[int], NoParams]("--sql\nSELECT id FROM users")
# error: [params-type-mismatch] "None takes none but the query has 1 parameter"
u_f = SQL[tuple[str], Optional[tuple[int]]]("--sql\nSELECT name FROM users WHERE id = %s")
u_g = SQL[tuple[int], tuple[()] | None]("--sql\nSELECT id FROM users")
# error: [params-type-mismatch] "tuple[bytes] item 1 is bytes but query parameter 1 expects int"
u_h = SQL[tuple[str], Params]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "tuple[bytes] item 1 is bytes but query parameter 1 expects int"
u_i = SQL[tuple[str], Union[tuple[bytes], tuple[bytes]]]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "NoParams takes none but the query has 1 parameter"
u_j = SQL[tuple[str], NoParams | tuple[int]]("--sql\nSELECT name FROM users WHERE id = %s")
```

### Composite parameters

A row class, or `list[...]` of one, given for a parameter of a composite type is compared with
the composite's fields as values passed for them: their count, names and types. A field takes
`None`, a `str` the server coerces, and a number for any number type.

`schema.sql`:

```sql
CREATE TYPE point2 AS (x INTEGER, y INTEGER);
CREATE TYPE money2 AS (amount FLOAT8, cents INTEGER);
CREATE TYPE seg AS (a point2, b point2);
CREATE TABLE shapes (id INTEGER PRIMARY KEY, p point2, ps point2[], m money2, s seg);
```

```python
import datetime
from enum import IntEnum
from typing import Any, Literal, NamedTuple, TypedDict

from sqlty import SQL


class Point(NamedTuple):
    x: int
    y: int | str | None


class Kind(IntEnum):
    A = 1


class Loose(NamedTuple):
    x: Any
    y: Kind | Literal[1] | None


class Dated(NamedTuple):
    x: int
    y: datetime.date


class Wrong(NamedTuple):
    x: bytes | None
    y: int | None


class Flat(NamedTuple):
    x: int | None


class Renamed(NamedTuple):
    a: int | None
    y: int | None


class Money(NamedTuple):
    amount: int
    cents: int | float


class ByName(TypedDict):
    p: Wrong | None


class Seg(NamedTuple):
    a: Point | None
    b: Wrong


ok = SQL[None, tuple[Point]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s)")
ok_list = SQL[None, tuple[list[Point]]]("--sql\nINSERT INTO shapes (id, ps) VALUES (1, %s)")
# error: [params-type-mismatch] "Wrong.x is bytes | None but composite point2 field 'x' expects int"
bad = SQL[None, tuple[Wrong | None]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s)")
# error: [params-type-mismatch] "Flat has 1 fields but composite point2 has 2 fields"
short = SQL[None, tuple[Flat]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s)")
# error: [params-type-mismatch] "Renamed.a doesn't match composite point2 field 'x'"
renamed = SQL[None, tuple[Renamed]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s)")
# error: [params-type-mismatch] "Wrong.x is bytes | None but composite point2 field 'x' expects int"
bad_list = SQL[None, tuple[list[Wrong]]]("--sql\nINSERT INTO shapes (id, ps) VALUES (1, %s)")
# error: [params-type-mismatch] "Wrong.x is bytes | None but composite point2 field 'x' expects int"
by_name = SQL[None, ByName]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %(p)s)")
# error: [params-type-mismatch] "Seg.b.x is bytes | None but composite point2 field 'x' expects int"
nested = SQL[None, tuple[Seg]]("--sql\nINSERT INTO shapes (id, s) VALUES (1, %s)")
numbers = SQL[None, tuple[Money]]("--sql\nINSERT INTO shapes (id, m) VALUES (1, %s)")
# a type sqlty does not judge as a value, such as `Any` or an enum, fits
loose = SQL[None, tuple[Loose]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s)")
# error: [params-type-mismatch] "Dated.y is datetime.date but composite point2 field 'y' expects int"
dated = SQL[None, tuple[Dated]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s)")

# a cast takes anything; a scalar, or a list depth that does not match, is not compared
cast = SQL[None, tuple[Wrong]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s::point2)")
scalar = SQL[None, tuple[bytes]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s)")
flat_list = SQL[None, tuple[list[Wrong]]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s)")
```

A class imported from another module is compared the same way.

`models.py`:

```python
from typing import NamedTuple


class Wrong(NamedTuple):
    x: bytes | None
    y: int | None
```

```python
from models import Wrong
from sqlty import SQL

# error: [params-type-mismatch] "Wrong.x is bytes | None but composite point2 field 'x' expects int"
bad = SQL[None, tuple[Wrong]]("--sql\nINSERT INTO shapes (id, p) VALUES (1, %s)")
```

### Aliases and bases from other modules

`P` named by an alias is compared as the type the alias declares: `X = T`,
`X: TypeAlias = T` or `type X = T`, through other aliases and imports. A key of a base in another module has a type not known
here, so only the keys declared here are compared.

`pkg/base.py`:

```python
from typing import TypedDict


class Base(TypedDict):
    id: str
```

`pkg/aliases.py`:

```python
from typing import TypedDict


class ById(TypedDict):
    id: str


type Born = tuple[int]
Keyed = ById
```

`pkg/reexported.py`:

```python
from pkg.aliases import ById

Reexported = ById
```

```python
import datetime
from typing import TypeAlias

from sqlty import SQL
from pkg import aliases
from pkg.aliases import Born, Keyed
from pkg.reexported import Reexported
from pkg.base import Base

T = tuple[str | None, datetime.date]
Pair: TypeAlias = T
type Single = tuple[int]

# error: [params-type-mismatch] "T item 1 is str | None but query parameter 1 is not nullable"
q = SQL[None, T]("--sql\nUPDATE users SET name = %s WHERE born = %s")
# error: [params-type-mismatch] "Pair has 2 items but the query has 1 parameter"
r = SQL[tuple[str], Pair]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "Single item 1 is int but query parameter 1 expects str"
s = SQL[tuple[int], Single]("--sql\nSELECT id FROM users WHERE name = %s")
# error: [params-type-mismatch] "Born item 1 is int but query parameter 1 expects datetime.date"
t = SQL[tuple[int], Born]("--sql\nSELECT id FROM users WHERE born = %s")
# error: [params-type-mismatch] "aliases.Born item 1 is int but query parameter 1 expects datetime.date"
u = SQL[tuple[int], aliases.Born]("--sql\nSELECT id FROM users WHERE born = %s")
# error: [params-type-mismatch] "Keyed is a TypedDict but the query takes positional parameters"
v = SQL[tuple[str], Keyed]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "Reexported is a TypedDict but the query takes positional parameters"
w = SQL[tuple[str], Reexported]("--sql\nSELECT name FROM users WHERE id = %s")

# A key of a base in another module: its type is not known here, so only the keys declared here are compared.
class ByIdAndName(Base):
    name: int


# error: [params-type-mismatch] "ByIdAndName.name is int but query parameter 'name' expects str"
bq = SQL[tuple[str], ByIdAndName]("--sql\nSELECT name FROM users WHERE id = %(id)s AND name = %(name)s")
```

## Passed to a helper

A `SQL[R, P]` stored in a name and passed to a [registered helper](../../../docs/guide/helpers.md)
is checked as its query, and the arguments of the call against `P`, as a type checker
would. The helper needs no annotation.

```toml
[[tool.sqlty.functions]]
import-path = "pkg.db.fetch_one"
query-param = "query"
return-type-param = "form"

[[tool.sqlty.functions]]
import-path = "pkg.db.execute"
query-param = "query"
```

`pkg/db.py`:

```python
from typing import Any, LiteralString

async def fetch_one[T](conn: Any, query: LiteralString, form: type[T], /, **params: Any) -> T | None: ...
def execute(query: LiteralString, params: tuple[Any, ...]) -> None: ...
```

`pkg/queries.py`:

```python
from typing import TypedDict

from sqlty import SQL


class ById(TypedDict):
    id: int


BY_ID = SQL[tuple[str], ById]("--sql\nSELECT name FROM users WHERE id = %(id)s")
RENAME = SQL[tuple[()], tuple[str, int]]("--sql\nUPDATE users SET name = %s WHERE id = %s")
```

### Same module, imported and variants of `P`

A tuple with `...`, `typing.Any` and a type that is not a `TypedDict` leave the arguments to
the query, as for a string literal, and so does a `SQL[R]` without `P`. A local name is not the
constant.

```python
import typing
from typing import Any, LiteralString, TypedDict

from sqlty import SQL
from pkg import queries
from pkg.db import execute, fetch_one
from pkg.queries import BY_ID as IMPORTED_BY_ID


class ById(TypedDict):
    id: int


BY_ID = SQL[tuple[str], ById]("--sql\nSELECT name FROM users WHERE id = %(id)s")
RENAME = SQL[tuple[()], tuple[str, int]]("--sql\nUPDATE users SET name = %s WHERE id = %s")


async def run_same(conn: Any) -> None:
    await fetch_one(conn, BY_ID, tuple[str], id=1)
    await fetch_one(conn, BY_ID, tuple[str], id=True)
    # error: [param-type-mismatch] "parameter 'id' expects int, got str"
    await fetch_one(conn, BY_ID, tuple[str], id="not-an-int")
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    await fetch_one(conn, BY_ID, tuple[str])
    # error: [column-type-mismatch] "tuple[int] item 0 is int but query column 'name' infers str"
    await fetch_one(conn, BY_ID, tuple[int], id=1)
    execute(RENAME, ("ann", 1))
    # error: [param-type-mismatch] "parameter 2 expects int, got str"
    execute(RENAME, ("ann", "1"))
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    execute(RENAME, ("ann",))


# Imported.
async def run_imported(conn: Any) -> None:
    # error: [param-type-mismatch] "parameter 'id' expects int, got str"
    await fetch_one(conn, IMPORTED_BY_ID, tuple[str], id="not-an-int")
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    await fetch_one(conn, IMPORTED_BY_ID, tuple[str])
    # error: [param-type-mismatch] "parameter 1 expects str, got int"
    execute(queries.RENAME, (1, 1))


# Variants of `P`: a cast parameter takes any value, so only `P` says what it is.
Pair = tuple[str, int]
ALIASED = SQL[tuple[()], Pair]("--sql\nUPDATE users SET name = %s WHERE id = %s::INTEGER")
ANY = SQL[tuple[str], typing.Any]("--sql\nSELECT name FROM users WHERE id = %(id)s")
OPEN = SQL[tuple[()], tuple[int, ...]]("--sql\nUPDATE users SET name = %s WHERE id = %s")
PLAIN = "SELECT name FROM users WHERE id = %(id)s"
NO_P = SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = %(id)s")


def run_alias() -> None:
    execute(ALIASED, ("ann", 1))
    # error: [param-type-mismatch] "parameter 2 expects int, got str"
    execute(ALIASED, ("ann", "1"))


async def run_open(conn: Any) -> None:
    await fetch_one(conn, ANY, tuple[str], id="1")
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    await fetch_one(conn, ANY, tuple[str])
    execute(OPEN, ("ann", 1))
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    await fetch_one(conn, PLAIN, tuple[str])


async def run_without_p(conn: Any) -> None:
    await fetch_one(conn, NO_P, tuple[str], id="1")
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    await fetch_one(conn, NO_P, tuple[str])


async def run_local(conn: Any, BY_ID: LiteralString) -> None:
    await fetch_one(conn, BY_ID, tuple[str])
```

An argument whose type is not known fits any member of `P`, `None` fits an optional one, and
any list fits a `list[...]`.

```python
from typing import Any, TypedDict

from sqlty import SQL
from pkg.db import fetch_one


class ByIds(TypedDict):
    ids: list[int]
    name: str | None


BY_IDS = SQL[tuple[str], ByIds](
    "--sql\nSELECT name FROM users WHERE id = ANY(%(ids)s) AND name = %(name)s"
)


async def run(conn: Any, unknown: Any) -> None:
    await fetch_one(conn, BY_IDS, tuple[str], ids=[1, 2], name=None)
    await fetch_one(conn, BY_IDS, tuple[str], ids=list(range(3)), name=unknown)
    # error: [param-type-mismatch] "parameter 'ids' expects list[int], got int"
    await fetch_one(conn, BY_IDS, tuple[str], ids=1, name="ann")
```

### `P` imported by the module of the query

`pkg/types.py`:

```python
from typing import TypedDict


class ByName(TypedDict):
    name: str
```

`pkg/by_name.py`:

```python
from sqlty import SQL
from pkg.types import ByName

BY_NAME = SQL[tuple[int], ByName]("--sql\nSELECT id FROM users WHERE name = %(name)s")
```

```python
from typing import Any

from pkg.by_name import BY_NAME
from pkg.db import fetch_one


async def run(conn: Any) -> None:
    # error: [param-type-mismatch] "parameter 'name' expects str, got int"
    await fetch_one(conn, BY_NAME, tuple[int], name=1)
```

### Without `preview`

A name bound to a `SQL[R](...)` call is resolved without query variants; one bound
to a plain string is not.

```toml
[tool.sqlty]
preview = false
```

```python
from typing import Any

from sqlty import SQL
from pkg.db import fetch_one
from pkg.queries import BY_ID

PLAIN = "SELECT name FROM users WHERE id = %(id)s"


async def run(conn: Any) -> None:
    # error: [param-type-mismatch] "parameter 'id' expects int, got str"
    await fetch_one(conn, BY_ID, tuple[str], id="not-an-int")
    await fetch_one(conn, PLAIN, tuple[str])
```
