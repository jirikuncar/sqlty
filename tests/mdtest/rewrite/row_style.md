# Named row types

With `row-style`, `rewrite` and `check --fix` write a named row class instead of
`SQL[tuple[...]]` for a module-level query that only `sqlty.drivers` helpers run, as they
build each row as the class.

```toml
[tool.sqlty]
row-style = "namedtuple"
param-types = false
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
```

## A `NamedTuple` named after its target

```python
from sqlty.drivers.psycopg import execute

GET_USER = "--sql\nSELECT id, name, email FROM users WHERE id = %s"


def get_user(conn, user_id):
    return execute(conn, GET_USER, (user_id,)).fetchone()
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class GetUserRow(typing.NamedTuple):
# rewritten-file:     id: int
# rewritten-file:     name: str
# rewritten-file:     email: str | None
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: GET_USER = SQL[GetUserRow]("--sql\nSELECT id, name, email FROM users WHERE id = %s")
# rewritten-file:
# rewritten-file:
# rewritten-file: def get_user(conn, user_id):
# rewritten-file:     return execute(conn, GET_USER, (user_id,)).fetchone()
```

## Each style

### `typeddict`

```toml
[tool.sqlty]
row-style = "typeddict"
```

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersRow(typing.TypedDict):
# rewritten-file:     id: int
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: users = SQL[UsersRow]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
```

### `dataclass`

```toml
[tool.sqlty]
row-style = "dataclass"
```

```python
from sqlty.drivers import asyncpg

users = "--sql\nSELECT id, name FROM users"


async def all_users(conn):
    return await asyncpg.fetch(conn, users)
# rewritten-file: import dataclasses
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers import asyncpg
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: @dataclasses.dataclass
# rewritten-file: class UsersRow:
# rewritten-file:     id: int
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: users = SQL[UsersRow]("--sql\nSELECT id, name FROM users")
# rewritten-file:
# rewritten-file:
# rewritten-file: async def all_users(conn):
# rewritten-file:     return await asyncpg.fetch(conn, users)
```

### `pydantic`

```toml
[tool.sqlty]
row-style = "pydantic"
```

```python
import sqlty.drivers.rustmy as db

users = "--sql\nSELECT id, email FROM users"
rows = db.execute(conn, users).fetchall()
# rewritten-file: import pydantic
# rewritten-file: from sqlty import SQL
# rewritten-file: import sqlty.drivers.rustmy as db
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersRow(pydantic.BaseModel):
# rewritten-file:     id: int
# rewritten-file:     email: str | None
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: users = SQL[UsersRow]("--sql\nSELECT id, email FROM users")
# rewritten-file: rows = db.execute(conn, users).fetchall()
```

## Strip removes the class

```toml
[tool.sqlty]
row-style = "dataclass"
```

```python
import dataclasses

from sqlty import SQL
from sqlty.drivers.psycopg import execute


# sqlty: generated
@dataclasses.dataclass
class UsersRow:
    id: int
    name: str


users = SQL[UsersRow]("--sql\nSELECT id, name FROM users")
rows = execute(conn, users).fetchall()
# stripped: from sqlty.drivers.psycopg import execute
# stripped: users = "--sql\nSELECT id, name FROM users"
# stripped: rows = execute(conn, users).fetchall()
```

## `check` accepts the class it wrote

```python
import typing

from sqlty import SQL
from sqlty.drivers.psycopg import execute


# sqlty: generated
class GetUserRow(typing.NamedTuple):
    id: int
    name: str
    email: str | None


GET_USER = SQL[GetUserRow]("--sql\nSELECT id, name, email FROM users WHERE id = %s")
row = execute(conn, GET_USER, (1,)).fetchone()
# error:
```

## `check --fix` writes it too

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
# fixed: import typing
# fixed: from sqlty import SQL
# fixed: from sqlty.drivers.psycopg import execute
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class UsersRow(typing.NamedTuple):
# fixed:     id: int
# fixed:     name: str
# fixed:
# fixed:
# fixed:
# fixed: users = SQL[UsersRow]("--sql\nSELECT id, name FROM users")
# fixed: rows = execute(conn, users).fetchall()
```

## `check --fix` follows a changed query

The query gained `created_at` and lost `email`: the class keeps its name and gets the
query's fields.

```python
import typing

from sqlty import SQL
from sqlty.drivers.psycopg import execute


# sqlty: generated
class GetUserRow(typing.NamedTuple):
    id: int
    name: str
    email: str | None


GET_USER = SQL[GetUserRow]("--sql\nSELECT id, name, created_at FROM users WHERE id = %s")
row = execute(conn, GET_USER, (1,)).fetchone()
# fixed: import datetime
# fixed: import typing
# fixed:
# fixed: from sqlty import SQL
# fixed: from sqlty.drivers.psycopg import execute
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class GetUserRow(typing.NamedTuple):
# fixed:     id: int
# fixed:     name: str
# fixed:     created_at: datetime.datetime
# fixed:
# fixed:
# fixed: GET_USER = SQL[GetUserRow]("--sql\nSELECT id, name, created_at FROM users WHERE id = %s")
# fixed: row = execute(conn, GET_USER, (1,)).fetchone()
```

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT,
    created_at TIMESTAMP NOT NULL
);
CREATE TABLE docs (id INTEGER PRIMARY KEY, body JSONB NOT NULL, name TEXT NOT NULL);
CREATE TABLE bookings (id INTEGER PRIMARY KEY, during int4range NOT NULL);
```

### Keeping the class's own form and spelling

A `dataclass` keeps its decorator, and `datetime` is spelled as the module imports it. The
fields replace the old ones whole, with their comments.

```python
import dataclasses
from datetime import datetime

from sqlty import SQL
from sqlty.drivers.psycopg import execute


# sqlty: generated
@dataclasses.dataclass
class UsersRow:
    id: int
    name: str  # display name


users = SQL[UsersRow, tuple[int | None]]("--sql\nSELECT id, created_at FROM users WHERE id = %s")
rows = execute(conn, users, (1,)).fetchall()
# fixed: import dataclasses
# fixed: from datetime import datetime
# fixed:
# fixed: from sqlty import SQL
# fixed: from sqlty.drivers.psycopg import execute
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: @dataclasses.dataclass
# fixed: class UsersRow:
# fixed:     id: int
# fixed:     created_at: datetime
# fixed:
# fixed:
# fixed: users = SQL[UsersRow, tuple[int | None]]("--sql\nSELECT id, created_at FROM users WHERE id = %s")
# fixed: rows = execute(conn, users, (1,)).fetchall()
```

A JSON field keeps the type written for it, since the query only knows it as `typing.Any`.

```python
import typing

from sqlty import SQL
from sqlty.drivers.psycopg import execute


# sqlty: generated
class DocsRow(typing.NamedTuple):
    id: int
    body: dict[str, int]


docs = SQL[DocsRow]("--sql\nSELECT id, body, name FROM docs")
execute(conn, docs)
# fixed: import typing
# fixed:
# fixed: from sqlty import SQL
# fixed: from sqlty.drivers.psycopg import execute
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class DocsRow(typing.NamedTuple):
# fixed:     id: int
# fixed:     body: dict[str, int]
# fixed:     name: str
# fixed:
# fixed:
# fixed: docs = SQL[DocsRow]("--sql\nSELECT id, body, name FROM docs")
# fixed: execute(conn, docs)
```

### Classes it leaves alone

A class without the marker, one two queries share (wherever the second one is), one with
more than fields, and one whose query now has a column that is no field name keep their
fields; the `column-*` rules report them.

```python
import typing

import sqlty
from sqlty import SQL
from sqlty.drivers.psycopg import execute


class OwnRow(typing.NamedTuple):
    id: int


# sqlty: generated
class SharedRow(typing.NamedTuple):
    id: int


# sqlty: generated
class DottedRow(typing.NamedTuple):
    id: int


# sqlty: generated
class CountRow(typing.NamedTuple):
    n: int


# sqlty: generated
class NamedRow(typing.NamedTuple):
    id: int = 0


own = SQL[OwnRow]("--sql\nSELECT name FROM users")
first = SQL[SharedRow]("--sql\nSELECT name FROM users")
dotted = SQL[DottedRow]("--sql\nSELECT name FROM users")
count = SQL[CountRow]("--sql\nSELECT count(*) FROM users")
named = SQL[NamedRow]("--sql\nSELECT name FROM users")
execute(conn, own)
execute(conn, first)
execute(conn, dotted)
execute(conn, count)
execute(conn, named)


def ids(conn):
    return execute(conn, SQL[SharedRow]("--sql\nSELECT id FROM users")).fetchall()


ids_too = sqlty.SQL[DottedRow]("--sql\nSELECT id FROM users")
# fixed: import typing
# fixed:
# fixed: import sqlty
# fixed: from sqlty import SQL
# fixed: from sqlty.drivers.psycopg import execute
# fixed:
# fixed:
# fixed: class OwnRow(typing.NamedTuple):
# fixed:     id: int
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class SharedRow(typing.NamedTuple):
# fixed:     id: int
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class DottedRow(typing.NamedTuple):
# fixed:     id: int
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class CountRow(typing.NamedTuple):
# fixed:     n: int
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class NamedRow(typing.NamedTuple):
# fixed:     id: int = 0
# fixed:
# fixed:
# fixed: own = SQL[OwnRow]("--sql\nSELECT name FROM users")
# fixed: first = SQL[SharedRow]("--sql\nSELECT name FROM users")
# fixed: dotted = SQL[DottedRow]("--sql\nSELECT name FROM users")
# fixed: count = SQL[CountRow]("--sql\nSELECT count(*) FROM users")
# fixed: named = SQL[NamedRow]("--sql\nSELECT name FROM users")
# fixed: execute(conn, own)
# fixed: execute(conn, first)
# fixed: execute(conn, dotted)
# fixed: execute(conn, count)
# fixed: execute(conn, named)
# fixed:
# fixed:
# fixed: def ids(conn):
# fixed:     return execute(conn, SQL[SharedRow]("--sql\nSELECT id FROM users")).fetchall()
# fixed:
# fixed:
# fixed: ids_too = sqlty.SQL[DottedRow]("--sql\nSELECT id FROM users")
```

### A class of another form follows its own rules

With `row-style = "namedtuple"`, a generated Pydantic model still keeps Pydantic's limits: a
range column it cannot validate leaves it alone, while a `NamedTuple` would take it.

```toml
[tool.sqlty]
driver = "psycopg"
```

```python
import pydantic
import typing

from sqlty import SQL
from sqlty.drivers.psycopg import execute


# sqlty: generated
class SpansRow(pydantic.BaseModel):
    id: int


# sqlty: generated
class DuringRow(typing.NamedTuple):
    id: int


spans = SQL[SpansRow]("--sql\nSELECT id, during FROM bookings")
during = SQL[DuringRow]("--sql\nSELECT id, during FROM bookings")
execute(conn, spans)
execute(conn, during)
# fixed: import psycopg.types.range
# fixed: import pydantic
# fixed: import typing
# fixed:
# fixed: from sqlty import SQL
# fixed: from sqlty.drivers.psycopg import execute
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class SpansRow(pydantic.BaseModel):
# fixed:     id: int
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class DuringRow(typing.NamedTuple):
# fixed:     id: int
# fixed:     during: psycopg.types.range.Range[int]
# fixed:
# fixed:
# fixed: spans = SQL[SpansRow]("--sql\nSELECT id, during FROM bookings")
# fixed: during = SQL[DuringRow]("--sql\nSELECT id, during FROM bookings")
# fixed: execute(conn, spans)
# fixed: execute(conn, during)
```

## Parameter types follow the class

```toml
[tool.sqlty]
param-types = true
```

```python
from sqlty.drivers.psycopg import execute

by_id = "--sql\nSELECT name FROM users WHERE id = %s"
row = execute(conn, by_id, (1,)).fetchone()
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByIdRow(typing.NamedTuple):
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: by_id = SQL[ByIdRow, tuple[int | None]]("--sql\nSELECT name FROM users WHERE id = %s")
# rewritten-file: row = execute(conn, by_id, (1,)).fetchone()
```

## A query that keeps its `tuple`

### Also run by a driver method

`cursor.execute` returns tuples, whatever the row type says.

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
cur.execute(users)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
# rewritten-file: cur.execute(users)
```

### Passed to another function

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
log(users)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
# rewritten-file: log(users)
```

### Run by a helper that returns one value

```python
from sqlty.drivers.psycopg import scalar

count = "--sql\nSELECT count(*) AS n FROM users"
n = scalar(conn, count)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import scalar
# rewritten-file:
# rewritten-file: count = SQL[tuple[int]]("--sql\nSELECT count(*) AS n FROM users")
# rewritten-file: n = scalar(conn, count)
```

### Not run

```python
users = "--sql\nSELECT id, name FROM users"
# rewritten-file: from sqlty import SQL
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
```

### Columns without a field name

```python
from sqlty.drivers.psycopg import execute

counts = "--sql\nSELECT count(*), max(id) FROM users"
same = "--sql\nSELECT id, id FROM users"
private = "--sql\nSELECT id AS _id FROM users"
methods = "--sql\nSELECT id AS index FROM users"
execute(conn, counts)
execute(conn, same)
execute(conn, private)
execute(conn, methods)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: counts = SQL[tuple[int, int | None]]("--sql\nSELECT count(*), max(id) FROM users")
# rewritten-file: same = SQL[tuple[int, int]]("--sql\nSELECT id, id FROM users")
# rewritten-file: private = SQL[tuple[int]]("--sql\nSELECT id AS _id FROM users")
# rewritten-file: methods = SQL[tuple[int]]("--sql\nSELECT id AS index FROM users")
# rewritten-file: execute(conn, counts)
# rewritten-file: execute(conn, same)
# rewritten-file: execute(conn, private)
# rewritten-file: execute(conn, methods)
```

### Named by an annotated or unpacked target

```python
from sqlty.drivers.psycopg import execute

users: str = "--sql\nSELECT id, name FROM users"
first, second = "--sql\nSELECT id FROM users", "--sql\nSELECT name FROM users"
pending: str
rows = execute(conn, users, prepare=True).fetchall()
execute(conn, first)
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersRow(typing.NamedTuple):
# rewritten-file:     id: int
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: users: str = SQL[UsersRow]("--sql\nSELECT id, name FROM users")
# rewritten-file: first, second = SQL[tuple[int]]("--sql\nSELECT id FROM users"), SQL[tuple[str]]("--sql\nSELECT name FROM users")
# rewritten-file: pending: str
# rewritten-file: rows = execute(conn, users, prepare=True).fetchall()
# rewritten-file: execute(conn, first)
```

### Already wrapped

A query you wrapped keeps the row type you gave it.

```python
from sqlty import SQL
from sqlty.drivers.psycopg import execute

users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
rows = execute(conn, users).fetchall()
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
```

### Assigned more than once

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
if debug:
    users = "--sql\nSELECT id, name FROM users ORDER BY id"
rows = execute(conn, users).fetchall()
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: if debug:
# rewritten-file:     users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users ORDER BY id")
# rewritten-file: rows = execute(conn, users).fetchall()
```

### A Pydantic model's own names

```toml
[tool.sqlty]
row-style = "pydantic"
```

```python
from sqlty.drivers.psycopg import execute

config = "--sql\nSELECT id AS model_config FROM users"
json = "--sql\nSELECT name AS json FROM users"
execute(conn, config)
execute(conn, json)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: config = SQL[tuple[int]]("--sql\nSELECT id AS model_config FROM users")
# rewritten-file: json = SQL[tuple[str]]("--sql\nSELECT name AS json FROM users")
# rewritten-file: execute(conn, config)
# rewritten-file: execute(conn, json)
```

### A type Pydantic cannot validate

```toml
[tool.sqlty]
row-style = "pydantic"
driver = "psycopg"
```

`schema.sql`:

```sql
CREATE TABLE bookings (id INTEGER PRIMARY KEY, during int4range NOT NULL, at TIMESTAMP NOT NULL);
```

```python
from sqlty.drivers.psycopg import execute

spans = "--sql\nSELECT id, during FROM bookings"
times = "--sql\nSELECT id, at FROM bookings"
execute(conn, spans)
execute(conn, times)
# rewritten-file: import datetime
# rewritten-file: import psycopg.types.range
# rewritten-file: import pydantic
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class TimesRow(pydantic.BaseModel):
# rewritten-file:     id: int
# rewritten-file:     at: datetime.datetime
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: spans = SQL[tuple[int, psycopg.types.range.Range[int]]]("--sql\nSELECT id, during FROM bookings")
# rewritten-file: times = SQL[TimesRow]("--sql\nSELECT id, at FROM bookings")
# rewritten-file: execute(conn, spans)
# rewritten-file: execute(conn, times)
```

## Classes follow the queries

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id FROM users"
USERS = "--sql\nSELECT name FROM users"
emails = "--sql\nSELECT email FROM users"
execute(conn, users)
execute(conn, USERS)
execute(conn, emails)
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersRow(typing.NamedTuple):
# rewritten-file:     id: int
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersRow2(typing.NamedTuple):
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class EmailsRow(typing.NamedTuple):
# rewritten-file:     email: str | None
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: users = SQL[UsersRow]("--sql\nSELECT id FROM users")
# rewritten-file: USERS = SQL[UsersRow2]("--sql\nSELECT name FROM users")
# rewritten-file: emails = SQL[EmailsRow]("--sql\nSELECT email FROM users")
# rewritten-file: execute(conn, users)
# rewritten-file: execute(conn, USERS)
# rewritten-file: execute(conn, emails)
```

## Rows a write returns, and a query sqlty cannot read

```python
from sqlty.drivers.psycopg import execute

added = "--sql\nINSERT INTO users (id, name) VALUES (1, 'a') RETURNING id"
broken = "--sql\nSELECT id FROM nowhere"
execute(conn, added)
execute(conn, broken)
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class AddedRow(typing.NamedTuple):
# rewritten-file:     id: int
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: added = SQL[AddedRow]("--sql\nINSERT INTO users (id, name) VALUES (1, 'a') RETURNING id")
# rewritten-file: broken = "--sql\nSELECT id FROM nowhere"
# rewritten-file: execute(conn, added)
# rewritten-file: execute(conn, broken)
```

## A name already taken gets a number

```python
from sqlty.drivers.psycopg import execute

UsersRow = None
users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersRow2(typing.NamedTuple):
# rewritten-file:     id: int
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: UsersRow = None
# rewritten-file: users = SQL[UsersRow2]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
```

## One class per composite type

A composite column gets a class named after its type, shared by every query of the file
that reads it as a `tuple`, whichever way the query is run: `register_composite` builds it
in psycopg, one class per type. Nested composites and arrays of them are typed the same way.

`schema.sql`:

```sql
CREATE TYPE address AS (street TEXT, city TEXT, zip INT);
CREATE TYPE person AS (name TEXT, home address);
CREATE TABLE contacts (id INT PRIMARY KEY, home address NOT NULL, work address, past address[], who person);
```

```python
from sqlty import SQL
from sqlty.drivers.psycopg import execute

GET = "--sql\nSELECT id, home, work, past, who FROM contacts"
rows = execute(conn, GET).fetchall()
home = cur.execute("--sql\nSELECT home FROM contacts")
wrapped = SQL[tuple[tuple[str | None, str | None, int | None] | None]]("--sql\nSELECT work FROM contacts")
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Address(typing.NamedTuple):
# rewritten-file:     street: str | None
# rewritten-file:     city: str | None
# rewritten-file:     zip: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Person(typing.NamedTuple):
# rewritten-file:     name: str | None
# rewritten-file:     home: Address | None
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class GetRow(typing.NamedTuple):
# rewritten-file:     id: int
# rewritten-file:     home: Address
# rewritten-file:     work: Address | None
# rewritten-file:     past: list[Address] | None
# rewritten-file:     who: Person | None
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: GET = SQL[GetRow]("--sql\nSELECT id, home, work, past, who FROM contacts")
# rewritten-file: rows = execute(conn, GET).fetchall()
# rewritten-file: home = cur.execute(SQL[tuple[Address]]("--sql\nSELECT home FROM contacts"))
# rewritten-file: wrapped = SQL[tuple[Address | None]]("--sql\nSELECT work FROM contacts")
```

### `check` accepts the classes, and `strip` removes them

```python
import typing

from sqlty import SQL


# sqlty: generated
class Address(typing.NamedTuple):
    street: str | None
    city: str | None
    zip: int | None


home = SQL[tuple[Address, list[Address] | None]]("--sql\nSELECT home, past FROM contacts")
# error:
# stripped: home = "--sql\nSELECT home, past FROM contacts"
```

### `check --fix` reuses a class when a query changes, under its own name

```python
import typing

from sqlty import SQL
from sqlty.drivers.psycopg import execute


Address = None


# sqlty: generated
class Address2(typing.NamedTuple):
    street: str | None
    city: str | None
    zip: int | None


# sqlty: generated
class GetRow(typing.NamedTuple):
    id: int


GET = SQL[GetRow]("--sql\nSELECT id, work FROM contacts")
rows = execute(conn, GET).fetchall()
# fixed: import typing
# fixed:
# fixed: from sqlty import SQL
# fixed: from sqlty.drivers.psycopg import execute
# fixed:
# fixed:
# fixed: Address = None
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class Address2(typing.NamedTuple):
# fixed:     street: str | None
# fixed:     city: str | None
# fixed:     zip: int | None
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class GetRow(typing.NamedTuple):
# fixed:     id: int
# fixed:     work: Address2 | None
# fixed:
# fixed:
# fixed: GET = SQL[GetRow]("--sql\nSELECT id, work FROM contacts")
# fixed: rows = execute(conn, GET).fetchall()
```

### Each style

```toml
[tool.sqlty]
row-style = "pydantic"
```

```python
from sqlty.drivers.psycopg import execute

GET = "--sql\nSELECT home FROM contacts"
rows = execute(conn, GET).fetchall()
# rewritten-file: import pydantic
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Address(pydantic.BaseModel):
# rewritten-file:     street: str | None
# rewritten-file:     city: str | None
# rewritten-file:     zip: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class GetRow(pydantic.BaseModel):
# rewritten-file:     home: Address
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: GET = SQL[GetRow]("--sql\nSELECT home FROM contacts")
# rewritten-file: rows = execute(conn, GET).fetchall()
```

### A composite whose field names cannot be fields keeps its `tuple`

`schema.sql`:

```sql
CREATE TYPE pair AS (count INT, "class" TEXT);
CREATE TABLE t (p pair);
```

```python
q = cur.execute("--sql\nSELECT p FROM t")
# rewritten-file: from sqlty import SQL
# rewritten-file: q = cur.execute(SQL[tuple[tuple[int | None, str | None] | None]]("--sql\nSELECT p FROM t"))
```

### A name already taken, and items it leaves alone

```python
from sqlty import SQL

Address = None
home = cur.execute("--sql\nSELECT home FROM contacts")
mine = SQL[tuple[tuple[str, str, int]]]("--sql\nSELECT home FROM contacts")
broken = SQL[tuple[tuple[int]]]("--sql\nSELEC home")
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Address2(typing.NamedTuple):
# rewritten-file:     street: str | None
# rewritten-file:     city: str | None
# rewritten-file:     zip: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: Address = None
# rewritten-file: home = cur.execute(SQL[tuple[Address2]]("--sql\nSELECT home FROM contacts"))
# rewritten-file: mine = SQL[tuple[tuple[str, str, int]]]("--sql\nSELECT home FROM contacts")
# rewritten-file: broken = SQL[tuple[tuple[int]]]("--sql\nSELEC home")
```

### A composite field typed by an override, and a JSON field

A composite with a JSON field keeps its `tuple`.

```toml
[tool.sqlty]
row-style = "pydantic"

[tool.sqlty.types]
ADDRESS = "str"
```

`schema.sql`:

```sql
CREATE TYPE address AS (street TEXT);
CREATE TYPE person AS (name TEXT, home address);
CREATE TYPE doc AS (body JSONB);
CREATE TABLE t (who person, d doc);
```

```python
x = cur.execute("--sql\nSELECT who, d FROM t")
# rewritten-file: import pydantic
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Person(pydantic.BaseModel):
# rewritten-file:     name: str | None
# rewritten-file:     home: str | None
# rewritten-file:
# rewritten-file:
# rewritten-file: x = cur.execute(SQL[tuple[Person | None, tuple[typing.Any | None] | None]]("--sql\nSELECT who, d FROM t"))
```

## `tuple`, the default, writes no class

```toml
[tool.sqlty]
row-style = "tuple"
```

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
```
