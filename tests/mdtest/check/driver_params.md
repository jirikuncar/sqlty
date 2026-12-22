# Check arguments of driver execute calls

`execute`, `executemany` and the asyncpg fetch methods, `fetchmany` among them, are checked when the file
shows what the receiver is: a variable bound to `psycopg.connect(...)`,
`sqlite3.connect(...)`, `aiosqlite.connect(...)` or `asyncpg.connect(...)`, to
`<connection>.cursor()`, or annotated with a driver class. The query is a
literal, `SQL[T]("...")` of one, or a name assigned once to one.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## psycopg

A cursor, a connection, a signed float, a connection an asyncpg pool lends, `executemany`
over each row and over a row it cannot read, a query bound to a name or wrapped in `SQL`,
and a receiver annotated with a driver class are all checked. psycopg takes a sequence or
a mapping of parameters and raises `TypeError` for a single value. It raises for a mapping of
`%s` parameters, a sequence of `%(name)s` ones, and a query with both.

```python
import asyncpg
import psycopg
from decimal import Decimal
from sqlty import SQL

# A cursor and a connection.
with psycopg.connect("dbname=x") as wconn:
    with wconn.cursor() as wcur:
        wcur.execute("SELECT id FROM users WHERE id = %s", (1,))
        # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
        wcur.execute("SELECT id FROM users WHERE id = %s", (b"1",))
        # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
        wcur.execute("SELECT id FROM users WHERE id = %s AND age = %s", (1,))
        # error: [param-count-mismatch] "query has 1 parameter, the call passes 0"
        wcur.execute("SELECT id FROM users WHERE id = %s")
        wcur.execute("SELECT id FROM users")
        # error: [extra-param] "call passes extra parameter 'id'"
        wcur.execute("SELECT id FROM users", {"id": 1})
    # error: [param-type-mismatch] "parameter 2 is not nullable, got None"
    wconn.execute("INSERT INTO users (id, name) VALUES (%s, %s)", (1, None))
    # error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
    wconn.execute("DELETE FROM users WHERE id = %(id)s", {"id": b"1"})
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    wconn.execute("DELETE FROM users WHERE id = %s", params=(b"1",))

# A signed float.
conn = psycopg.connect("dbname=x")
# error: [param-type-mismatch] "parameter 1 expects str, got float"
conn.execute("DELETE FROM users WHERE name = %s", (-1.5,))

# A connection an asyncpg pool lends.
async def pooled() -> None:
    pool = await asyncpg.create_pool()
    async with pool.acquire() as lent:
        # error: [param-count-mismatch] "query has 1 parameter, the call passes 0"
        await lent.fetch("SELECT id FROM users WHERE id = $1")

# executemany checks each row.
cur = conn.cursor()
cur.executemany("INSERT INTO users (id, name) VALUES (%s, %s)", [(1, "a"), (2, "b")])
cur.executemany("INSERT INTO users (id, name) VALUES (%s, %s)", [(1, "a"), (2.5, "b")])

# executemany over a row it cannot read.
def load(cur: psycopg.Cursor, row) -> None:
    cur.executemany("INSERT INTO users (id, name) VALUES (%s, %s)", [row])
    # error: [param-type-mismatch] "parameters are a single int, which psycopg rejects"
    cur.executemany("DELETE FROM users WHERE id = %s", [1, 2])

# A single value is not a sequence of parameters.
def find(cur: psycopg.Cursor, user_id: int, name: str) -> None:
    cur.execute("SELECT id FROM users WHERE id = %s", (user_id,))
    cur.execute("SELECT id FROM users", None)
    # error: [param-type-mismatch] "parameters are a single int, which psycopg rejects"
    cur.execute("SELECT id FROM users WHERE id = %s", user_id)
    # error: [param-type-mismatch] "parameters are a single str, which psycopg rejects"
    cur.execute("SELECT id FROM users WHERE name = %s", name)
    # error: [param-type-mismatch] "parameters are a single decimal.Decimal, which psycopg rejects"
    cur.execute("SELECT id FROM users WHERE age = %s", params=Decimal(1))
    # error: [param-type-mismatch] "parameters are a single int, which psycopg rejects"
    cur.executemany("DELETE FROM users WHERE id = %s", [1, 2])

# `%s` takes a sequence and `%(name)s` a mapping.
def placeholders(cur: psycopg.Cursor) -> None:
    # error: [param-type-mismatch] "parameters are a mapping, which psycopg binds only to `%(name)s`: pass a sequence"
    cur.execute("SELECT id FROM users WHERE id = %s", {"id": 1})
    # error: [param-type-mismatch] "parameters are a sequence, which psycopg binds only to `%s`: pass a mapping"
    cur.execute("SELECT id FROM users WHERE id = %(id)s", (1,))
    # error: [param-type-mismatch] "query mixes `%s` and `%(name)s` placeholders, which psycopg rejects"
    cur.execute("SELECT id FROM users WHERE id = %s OR name = %(name)s", {"name": "a"})

# psycopg reads only `%s` and `%(name)s`: `$n` and `?` are no placeholders to it. A `$1` in a
# string, a `%(name)s` used twice and the `?` JSONB operator are fine.
def foreign_placeholders(cur: psycopg.Cursor, data: str) -> None:
    # error: [param-count-mismatch] "query has placeholders other than `%s` and `%(name)s`, which psycopg does not read (`$1`, `?`, `:name`)"
    cur.execute("SELECT name FROM users WHERE id = %s AND age = $2", (1, 2))
    # error: [param-count-mismatch] "query has placeholders other than `%s` and `%(name)s`, which psycopg does not read (`$1`, `?`, `:name`)"
    cur.execute("SELECT name FROM users WHERE id = %s AND age = ?", (1, 2))
    # error: [param-count-mismatch] "query has placeholders other than `%s` and `%(name)s`, which psycopg does not read (`$1`, `?`, `:name`)"
    cur.execute("SELECT name FROM users WHERE id = $1", (1,))
    cur.execute("SELECT name FROM users WHERE id = %s AND name <> '$1'", (1,))
    cur.execute("SELECT name FROM users WHERE id = %(id)s OR age = %(id)s", {"id": 1})
    cur.execute("SELECT name FROM users WHERE %s::JSONB ? 'key'", (data,))

# A query bound to a name or wrapped in SQL.
QUERY = "DELETE FROM users WHERE id = %s"
WRAPPED = SQL[tuple[()]]("--sql\nDELETE FROM users WHERE id = %s")
# error: [param-type-mismatch] "parameter 1 expects int, got bytes"
conn.execute(QUERY, (b"1",))
# error: [param-type-mismatch] "parameter 1 expects int, got bytes"
conn.execute(WRAPPED, (b"1",))

# An annotated receiver.
def annotated(cur: psycopg.Cursor, age: bytes) -> None:
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    cur.execute("DELETE FROM users WHERE age = %s", (age,))
```

### Annotated through an alias, a `NewType`, a subscript or a `type` alias

A receiver annotated with a name the module binds once to a driver class, or to a
`NewType` of one, is that driver's. `Connection[Row]` is a `Connection`, whatever its row
type, also through a `type` alias or an older alias.

```python
from typing import NewType, TypeAlias
from psycopg import AsyncConnection, Connection, Cursor
import psycopg

Conn = psycopg.Connection
PgConn = NewType("PgConn", psycopg.Connection)
Wrapped = NewType("Wrapped", Conn)
Cur: TypeAlias = psycopg.Cursor

def remove(conn: Conn, c2: PgConn, c3: Wrapped, cur: Cur, age: bytes) -> None:
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    conn.execute("DELETE FROM users WHERE age = %s", (age,))
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    c2.execute("DELETE FROM users WHERE age = %s", (age,))
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    c3.execute("DELETE FROM users WHERE age = %s", (age,))
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    cur.execute("DELETE FROM users WHERE age = %s", (age,))

type TConn = Connection[tuple[object, ...]]
type Generic[R] = Connection[R]

async def subscripted(
    bare: Connection,
    conn: Connection[tuple[object, ...]],
    aconn: AsyncConnection[dict[str, object]],
    cur: Cursor[tuple[int]],
    aliased: TConn,
    generic: Generic[tuple[int]],
    age: bytes,
) -> None:
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    bare.execute("SELECT id FROM users WHERE name = %s AND age > %s", ("a",))
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    conn.execute("SELECT id FROM users WHERE name = %s AND age > %s", ("a",))
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    await aconn.execute("SELECT id FROM users WHERE name = %s AND age > %s", ("a",))
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    cur.execute("SELECT id FROM users WHERE name = %s AND age > %s", ("a",))
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    aliased.execute("SELECT id FROM users WHERE name = %s AND age > %s", ("a",))
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    generic.execute("SELECT id FROM users WHERE name = %s AND age > %s", ("a",))
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    conn.execute("DELETE FROM users WHERE age = %s", (age,))
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    aliased.execute("DELETE FROM users WHERE age = %s", (age,))

OldConn = Connection[tuple[object, ...]]
Typed: TypeAlias = Connection[tuple[int]]

def older(conn: OldConn, typed: Typed, age: bytes) -> None:
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    conn.execute("DELETE FROM users WHERE age = %s", (age,))
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    typed.execute("DELETE FROM users WHERE age = %s", (age,))
```

#### Not when the name is bound twice

```python
import psycopg

Conn = psycopg.Connection
Conn = object

def remove(conn: Conn, age: bytes) -> None:
    # error:
    conn.execute("DELETE FROM users WHERE age = %s", (age,))
```

#### Imported from another module

A `NewType` or alias of a driver class that another checked module binds is that driver's
too, also through a package that re-exports it, a name that module binds to the class, or a
`NewType` of a name it imports. A cycle of such names is no driver.

`db/types.py`:

```python
from functools import partial
from typing import Any, NewType
from psycopg import AsyncConnection, Connection

Tx = NewType("Tx", AsyncConnection[Any])
Conn = Connection
Local = NewType("Local", Conn)
Twice = Connection
Twice = int
Rebound = NewType("Rebound", Twice)
Shadowed = NewType("Shadowed", int)
Made = partial("Made", Connection)
```

`db/__init__.py`:

```python
from db.types import Tx as Transaction
```

`db/pool.py`:

```python
from typing import NewType
from db.types import Conn
from db.cycle import Loop

Pooled = NewType("Pooled", Conn)
Cycle = NewType("Cycle", Loop)
```

`db/cycle.py`:

```python
from db.pool import Cycle

Loop = Cycle
```

```python
import db.types
from db import Transaction
from db.pool import Cycle, Pooled
from db.types import Conn, Local, Made, Rebound, Shadowed, Tx

async def run(
    tx: Tx,
    again: Transaction,
    conn: Conn,
    local: Local,
    dotted: db.types.Tx,
    other: Shadowed,
    made: Made,
    rebound: Rebound,
    pooled: Pooled,
    cycle: Cycle,
) -> None:
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    await tx.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    await again.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    conn.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    local.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    await dotted.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    other.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    made.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    rebound.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    pooled.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    cycle.execute("SELECT id FROM users WHERE id = %s", (1, 2))
```

Not when the module binds the imported name again:

```python
from db.types import Tx

Tx = object

async def run(tx: Tx) -> None:
    await tx.execute("SELECT id FROM users WHERE id = %s", (1, 2))
    # error:
```

#### A `type` statement is only an annotation

Its value is never evaluated as a query or a connection, and it rebinds the name.

```python
import psycopg

type Q = "DELETE FROM users WHERE age = %s"
type conn = psycopg.connect("dbname=x")
Conn = psycopg.Connection
type Conn = int

def remove(c: psycopg.Connection, other: Conn, age: bytes) -> None:
    c.execute(Q, (age,))
    conn.execute("DELETE FROM users WHERE age = %s", (b"1",))
    other.execute("DELETE FROM users WHERE age = %s", (age,))
    # error:
```

## The query is checked against the schema

The query of a driver call needs no `--sql` marker: a literal, or a name assigned once to
one, is checked against the schema like a marked query, once even when it has a marker.

```python
import psycopg

conn = psycopg.connect("dbname=x")
# error: [unknown-column] "column `nope` does not exist in `users`"
conn.execute("DELETE FROM users WHERE nope = %(id)s", {"id": 1})
# error: [unknown-table] "table `nope` is not defined in the schema"
conn.execute("SELECT id FROM nope")
ADD = "INSERT INTO users (id) VALUES (%s)"
# error: [insert-missing-column] "INSERT into `users` leaves out `name`, which is NOT NULL and has no default"
conn.execute(ADD, (1,))
# error: [unknown-column] "column `nope` does not exist in `users`"
conn.execute("--sql\nSELECT nope FROM users")
# error: [unparsed-query]
conn.execute("SELEC id FROM users")
conn.execute("SELECT id FROM users WHERE id = %s", (1,))
```

A marked t-string is read by its marker, not as a driver call:

```python
from sqlty import SQLTemplate

def find(x: int) -> None:
    # error: [unknown-column] "column `nope` does not exist in `users`"
    SQLTemplate[tuple[int]](t"--sql\nSELECT nope FROM users WHERE id = {x}")
```

`rewrite` leaves the query of a driver call as written:

```python
import psycopg

conn = psycopg.connect("dbname=x")
conn.execute("SELECT id FROM users WHERE id = %s", (1,))
# rewritten: import psycopg
# rewritten:
# rewritten: conn = psycopg.connect("dbname=x")
# rewritten: conn.execute("SELECT id FROM users WHERE id = %s", (1,))
```

## Unrecognised receivers and unknown arguments are skipped

A rebound name, a row from a variable and parameters passed as `**kwargs` are skipped too.
A query bound twice is read as a helper's is: the binding the call sees.

```python
import psycopg

def remove(db, params, other, *rest) -> None:
    db.execute("DELETE FROM users WHERE id = %s")
    db.execute("DELETE FROM users WHERE id = %s", (b"1",))

conn = psycopg.connect("dbname=x")
conn.execute("DELETE FROM users WHERE id = %s", params_variable)
conn.execute("DELETE FROM users WHERE id = %s", (*rest_args,))
conn.execute(query_variable, (b"1",))
conn.execute("DELETE FROM users WHERE id = %s", **options)

alias = conn
alias.execute("DELETE FROM users WHERE id = %s", (b"1",))
QUERY = "DELETE FROM users WHERE id = %s"
QUERY = "DELETE FROM users WHERE name = %s"
# error: [param-type-mismatch] "parameter 1 expects str, got bytes"
conn.execute(QUERY, (b"1",))
rows = [(1, b"a")]
cur = conn.cursor()
cur.executemany("INSERT INTO users (id, name) VALUES (%s, %s)", rows)
# error: [param-type-mismatch] "parameter 1 expects int, got bytes"
conn.execute("DELETE FROM users WHERE id = %s", (b"1",))
```

## asyncpg

`executemany` and `fetchmany` check each row of a list or tuple literal. The
`sqlty.drivers.asyncpg` helpers pass the arguments after the query as asyncpg does.

psycopg sends a `str` untyped, and the server converts it to the parameter's type.
asyncpg encodes each argument as its parameter's type instead: it rejects a `str` for
a number, a date or time, or an array, and takes a `bool` for a number.

```python
import asyncpg

from sqlty import SQL
from sqlty.drivers.asyncpg import execute, fetch, fetchrow, fetchval

async def methods() -> None:
    conn = await asyncpg.connect("postgres://x")
    await conn.fetch("SELECT id FROM users WHERE id = $1", 1)
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    await conn.fetch("SELECT id FROM users WHERE id = $1", b"1")
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    await conn.execute("DELETE FROM users WHERE id = $1 AND age = $2", 1)

async def many(rows: list[tuple[int, str]]) -> None:
    conn = await asyncpg.connect("postgres://x")
    await conn.executemany("INSERT INTO users (id, name) VALUES ($1, $2)", [(1, "a"), (2, "b")])
    await conn.executemany("INSERT INTO users (id, name) VALUES ($1, $2)", rows)
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    await conn.executemany("INSERT INTO users (id, name) VALUES ($1, $2)", [(1, "a"), (b"2", "b")])
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    await conn.fetchmany("INSERT INTO users (id, name) VALUES ($1, $2) RETURNING id", [(1,)])
    # error: [param-type-mismatch] "parameter 2 expects str, got int"
    await conn.fetchmany("INSERT INTO users (id, name) VALUES ($1, $2) RETURNING id", args=[[1, 2]])

async def helpers() -> None:
    conn = await asyncpg.connect("postgres://x")
    await fetch(conn, SQL[tuple[int]]("SELECT id FROM users WHERE id = $1"), 1)
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    await fetchrow(conn, SQL[tuple[int]]("SELECT id FROM users WHERE id = $1"), b"1")
    # error: [param-type-mismatch] "parameter 1 expects int, got str"
    await fetchval(conn, SQL[tuple[int]]("SELECT id FROM users WHERE id = $1"), "1")
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    await execute(conn, "DELETE FROM users WHERE id = $1 AND age = $2", 1)

async def text() -> None:
    conn = await asyncpg.connect("postgres://x")
    # error: [param-type-mismatch] "parameter 1 expects int, got str"
    await conn.fetch("SELECT id FROM users WHERE id = $1", "1")
    # error: [param-type-mismatch] "parameter 1 expects list[int], got str"
    await conn.fetch("SELECT id FROM users WHERE id = ANY($1)", "{1}")
    await conn.fetch("SELECT id FROM users WHERE name = $1 AND age = $2", "a", True)
    await conn.fetch("SELECT id FROM users WHERE id = $1::text::int", "1")
```

### A parameter shifted by an interval

PostgreSQL resolves `$1 - INTERVAL '3 months'` before the comparison around it: an
untyped `$1` becomes an `interval`, and comparing that with a `timestamptz` fails.
psycopg sends the type of a `datetime`, so the query works there, but asyncpg sends
parameters untyped. A cast fixes it. A shifted parameter stored in a column takes the column's type the same way.
Alone, it is an `interval` to asyncpg, and any date, time or `timedelta` to psycopg.

`schema.sql`:

```sql
CREATE TABLE keys (id INTEGER PRIMARY KEY, created_at TIMESTAMPTZ NOT NULL);
```

```python
import datetime

import asyncpg
import psycopg

async def shifted(now: datetime.datetime) -> None:
    conn = await asyncpg.connect("postgres://x")
    # error: [param-type-mismatch] "parameter 1 is an `interval` to PostgreSQL, as asyncpg sends it untyped, so it cannot stand for a `timestamptz`: cast it, `$1::timestamptz`"
    await conn.execute("DELETE FROM keys WHERE created_at < $1 - INTERVAL '3 months'", now)
    await conn.execute("DELETE FROM keys WHERE created_at < $1::timestamptz - INTERVAL '3 months'", now)
    with psycopg.connect("dbname=x") as sync:
        sync.execute("DELETE FROM keys WHERE created_at < %s - INTERVAL '3 months'", (now,))

async def stored(now: datetime.datetime) -> None:
    conn = await asyncpg.connect("postgres://x")
    # error: [param-type-mismatch] "parameter 1 is an `interval` to PostgreSQL, as asyncpg sends it untyped, so it cannot stand for a `timestamptz`: cast it, `$1::timestamptz`"
    await conn.execute("INSERT INTO keys (id, created_at) VALUES (1, $1 + INTERVAL '1 day')", now)
    # error: [param-type-mismatch] "parameter 1 is an `interval` to PostgreSQL, as asyncpg sends it untyped, so it cannot stand for a `timestamptz`: cast it, `$1::timestamptz`"
    await conn.execute("UPDATE keys SET created_at = $1 - INTERVAL '1 day' WHERE id = 1", now)
    # error: [param-type-mismatch] "parameter 1 expects datetime.timedelta, got datetime.datetime"
    await conn.fetch("SELECT $1 + INTERVAL '1 day'", now)
    await conn.fetch("SELECT $1 + INTERVAL '1 day'", datetime.timedelta(days=1))
    with psycopg.connect("dbname=x") as sync:
        sync.execute(
            "INSERT INTO keys (id, created_at) SELECT n, %s + n * INTERVAL '1 second' FROM generate_series(1, 3) n",
            (now,),
        )
        sync.execute("SELECT %s + INTERVAL '1 day'", (now,))
        sync.execute("SELECT %s + INTERVAL '1 day'", (datetime.date.today(),))
```

### A placeholder PostgreSQL resolves as text

Each side of a `UNION`, a sub-SELECT in `SET (a, b) = (SELECT ...)` and `VALUES` after a
`WITH` clause resolve an untyped `$1` as `text` before PostgreSQL sees the column it is
stored in, and `text` is not assigned to an `integer` column. A cast fixes it for asyncpg;
psycopg sends the type of an `int`. A `text` column takes it as is.

```python
import asyncpg
import psycopg

async def main(name: str, age: int) -> None:
    conn = await asyncpg.connect("postgres://x")
    # error: [param-type-mismatch] "parameter 2 is an `text` to PostgreSQL, as asyncpg sends it untyped, so it cannot stand for a `int`: cast it, `$2::int`"
    await conn.execute("UPDATE users SET (name, age) = (SELECT $1, $2) WHERE id = 1", name, age)
    await conn.execute("UPDATE users SET (name, age) = (SELECT $1, $2::int) WHERE id = 1", name, age)
    await conn.execute("UPDATE users SET (name, age) = ($1, $2) WHERE id = 1", name, age)
    await conn.execute("INSERT INTO users (id, name, age) SELECT 1, $1, $2", name, age)
    with psycopg.connect("dbname=x") as sync:
        sync.execute("UPDATE users SET (name, age) = (SELECT %s, %s) WHERE id = 1", (name, age))
```

## Names are resolved per scope

A module-level connection does not make a loop variable, a parameter or a comprehension variable
one, and a rebinding in one function leaves the others alone.

```python
import psycopg

conn = psycopg.connect("dbname=x")

def other(conns, conn2, conn3: "Fake"):
    for conn in conns:
        conn.execute("DELETE FROM users WHERE id = %s")
    conn2.execute("DELETE FROM users WHERE id = %s")
    conn3.execute("DELETE FROM users WHERE id = %s")

def shadowed(conn):
    conn.execute("DELETE FROM users WHERE id = %s")

def fake():
    conn = Fake()
    conn.execute("DELETE FROM users WHERE id = %s")

def comprehension(conns):
    return [c.execute("DELETE FROM users WHERE id = %s") for c in conns]

def with_other():
    with open_something() as conn:
        conn.execute("DELETE FROM users WHERE id = %s")

def inner():
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 0"
    conn.execute("DELETE FROM users WHERE id = %s")

# One scope does not leak into another.
def first():
    conn = psycopg.connect("dbname=x")
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 0"
    conn.execute("DELETE FROM users WHERE id = %s")

def second():
    conn = Fake()
    conn.execute("DELETE FROM users WHERE id = %s")

# Type parameters and a name bound through itself.
def generic[T](x: T) -> None:
    conn = psycopg.connect("dbname=x")
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 0"
    conn.execute("DELETE FROM users WHERE id = %s")

def circular():
    cur = cur.cursor()
    cur.execute("DELETE FROM users WHERE id = %s")
```

### Rebinding makes a name unknown

```python
import psycopg

conn = psycopg.connect("dbname=x")
conn = Fake()
conn.execute("DELETE FROM users WHERE id = %s")
# error:
```

## A driver method also configured as a helper

Its parameters and its query are reported once.

```toml
[[tool.sqlty.functions]]
import-path = "psycopg.Connection.execute"
query-param = "query"
```

`psycopg.py`:

```python
from typing import Any

class Connection:
    def execute(self, query: str, params: Any = None) -> Any: ...
```

```python
import psycopg

def rename(conn: psycopg.Connection) -> None:
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    conn.execute("--sql\nUPDATE users SET name = %s WHERE id = %s", ("a",))
    # error: [unknown-column] "column `nope` does not exist in `users`"
    conn.execute("SELECT nope FROM users")
```

## SQLAlchemy `text()`

`execute(text(query), {...})` of a connection or session, blocking or async, checks a dict
literal against the query's `:name` parameters, like a psycopg `%(name)s` dict. A query
named before the call is followed through `text()`, and a dict that is not a literal is
not checked.

```python
from typing import Any

import sqlalchemy
from sqlalchemy import Connection, text
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import Session
from sqlty import SQL


def find(conn: Connection, session: Session, values: dict[str, Any]) -> None:
    conn.execute(text("SELECT id FROM users WHERE id = :id"), {"id": 1})
    # error: [extra-param] "call passes extra parameter 'idd'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    conn.execute(text("SELECT id FROM users WHERE id = :id"), {"idd": 1})
    # error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
    session.execute(text(SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE id = :id")), {"id": b"1"})
    # error: [param-count-mismatch] "call is missing parameter 'age'"
    conn.execute(sqlalchemy.text("UPDATE users SET age = :age WHERE id = :id"), parameters={"id": 1})
    stmt = text("SELECT id FROM users WHERE name = :name")
    # error: [param-type-mismatch] "parameter 'name' expects str, got int"
    session.execute(stmt, params={"name": 1})
    conn.execute(text("SELECT id FROM users WHERE id = :id"), values)
    conn.execute(text("SELECT id FROM users WHERE id = :id"), [{"id": 1}, {"id": 2}])
    conn.execute(text("SELECT id FROM users"))
    conn.execute(sqlalchemy.literal_column("SELECT id FROM users WHERE id = :id"), {"idd": 1})


async def find_async(session: AsyncSession) -> None:
    # error: [extra-param] "call passes extra parameter 'idd'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    await session.execute(text("SELECT id FROM users WHERE id = :id"), {"idd": 1})
```

### `sqlty.drivers.sqlalchemy`

`execute(conn, query, params)` and `scalar(conn, query, params)` check a mapping literal, or
a mapping of known type, against the query's `:name` parameters, by position or as `params=`.
A query bound with `SQL.bind` is checked too.

```python
from typing import Any, TypedDict

from sqlalchemy import Connection
from sqlalchemy.orm import Session
from sqlty import SQL
from sqlty.drivers.sqlalchemy import execute, scalar

by_id = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users WHERE id = :id")


class ById(TypedDict):
    id: int


def find(conn: Connection, session: Session, typed: ById, values: dict[str, Any]) -> None:
    execute(conn, by_id, {"id": 1})
    execute(conn, by_id, typed)
    execute(conn, by_id, values)
    # error: [extra-param] "call passes extra parameter 'idd'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    execute(session, by_id, {"idd": 1})
    # error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
    execute(conn, by_id, params={"id": b"1"})
    # error: [param-type-mismatch] "parameter 'id' expects int, got str"
    scalar(conn, SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = :id"), {"id": "1"})
    execute(conn, by_id.bind({"id": 1}))
    # error: [extra-param] "call passes extra parameter 'idd'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    execute(conn, by_id.bind({"idd": 1}))
```

### `scalar`, `scalars`, `stream` and `stream_scalars`

The methods of a connection or session that return values or a stream of rows take the same
`text()` statement and dict as `execute`.

```python
from sqlalchemy import Connection, text
from sqlalchemy.ext.asyncio import AsyncConnection
from sqlalchemy.orm import Session
from sqlty import SQL

BY_ID = SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = :id")


def find(conn: Connection, session: Session) -> None:
    conn.scalar(text(BY_ID), {"id": 1})
    # error: [extra-param] "call passes extra parameter 'idd'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    conn.scalar(text(BY_ID), {"idd": 1})
    # error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
    conn.scalars(text(BY_ID), parameters={"id": b"1"})
    # error: [extra-param] "call passes extra parameter 'idd'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    session.scalar(text(BY_ID), {"idd": 1})
    # error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
    session.scalars(text(BY_ID), params={"id": b"1"})
    session.scalars(text(BY_ID), params={"id": 1})


async def find_async(conn: AsyncConnection) -> None:
    # error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
    await conn.scalar(text(BY_ID), {"id": b"1"})
    # error: [extra-param] "call passes extra parameter 'idd'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    await conn.stream(text(BY_ID), {"idd": 1})
    # error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
    await conn.stream_scalars(text(BY_ID), {"id": b"1"})
    await conn.stream(text(BY_ID), {"id": 1})
```

### A dialect that does not read `:name`

```toml
[tool.sqlty]
dialect = "duckdb"
```

```python
from sqlalchemy import Connection, text
from sqlty.drivers.sqlalchemy import execute


def find(conn: Connection) -> None:
    # error:
    conn.execute(text("SELECT id FROM users WHERE id = :id"), {"id": 1})
    execute(conn, "SELECT id FROM users WHERE id = :id", {"idd": 1})
```

## Django

A cursor of `django.db.connection` or of `connections[...]`, or annotated as Django's
`CursorWrapper`, is checked like a psycopg one: `%s` takes a sequence and `%(name)s` a
mapping, on every database backend. So is `Model.objects.raw(query, params)`.

```python
from django.db import connection, connections
from django.db.backends.utils import CursorWrapper

from app.models import User


def find(pk: int, typed: CursorWrapper) -> None:
    with connection.cursor() as cursor:
        cursor.execute("SELECT id FROM users WHERE id = %s", [pk])
        # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
        cursor.execute("SELECT id FROM users WHERE id = %s", [pk, 2])
        # error: [param-type-mismatch] "parameters are a single int, which django rejects: pass a sequence, `(value,)`"
        cursor.execute("SELECT id FROM users WHERE id = %s", pk)
        # error: [param-count-mismatch] "query has placeholders other than `%s` and `%(name)s`, which django does not read (`$1`, `?`, `:name`)"
        cursor.execute("SELECT id FROM users WHERE id = $1", [pk])
        # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
        cursor.executemany("UPDATE users SET name = %s WHERE id = %s", [("a", 1), ("b",)])
        # error: [extra-param] "call passes extra parameter 'idd'"
        # error: [param-count-mismatch] "call is missing parameter 'id'"
        cursor.execute("SELECT id FROM users WHERE id = %(id)s", {"idd": pk})
    other = connections["replica"].cursor()
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    other.execute("SELECT id FROM users WHERE id = %s", [pk, 2])
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    typed.execute("SELECT id FROM users WHERE id = %s", params=[b"1"])
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    User.objects.raw("SELECT id, name FROM users WHERE id = %s", [pk, 2])
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    User.objects.raw("SELECT id, name FROM users WHERE id = %s", params=[b"1"])
    User.objects.raw("SELECT id, name FROM users WHERE id = %s", [pk])
    User.objects.raw(typed.query, [pk, 2])
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    User.objects.raw("--sql\nSELECT id, name FROM users WHERE id = %s", [pk, 2])
```

### A module that only imports its models

```python
from app.models import User


def find(pk: int) -> None:
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    User.objects.raw("SELECT id FROM users WHERE id = %s", [pk, 2])
```

### A local name shadows `django.db.connection`

```python
import sqlite3

from django.db import connection


def find(connection: sqlite3.Connection) -> None:
    cursor = connection.cursor()
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    cursor.execute("SELECT id FROM users WHERE id = ?", (1, 2))
```

### Django on SQLite also reads `?`

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from django.db import connection


def find(pk: int) -> None:
    with connection.cursor() as cursor:
        cursor.execute("SELECT id FROM users WHERE id = ?", [pk])
        # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
        cursor.execute("SELECT id FROM users WHERE id = ? AND age = %s", [pk])
```

## The `sqlty.drivers.psycopg` helpers

`execute` and `scalar` are checked like the connection methods, so a query's
parameters are counted without a type checker reading `P` of `SQL[T, P]`. A
single argument after the query of `scalar` is its parameters only when it is a
literal of them, as it may be the row type.

```python
import psycopg
from sqlty import SQL
from sqlty.drivers import psycopg as typed
from sqlty.drivers.psycopg import execute, scalar

BY_ID = SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = %s AND age = %s")

def run(conn: psycopg.Connection, ids: tuple[int, int]) -> None:
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    execute(conn, SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = %s AND age = %s"), (1,))
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    execute(conn, BY_ID, params=(1,))
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 0"
    typed.execute(conn, BY_ID)
    # error: [param-type-mismatch] "parameters are a single int, which psycopg rejects"
    execute(conn, "SELECT name FROM users WHERE id = %s", 1)
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    scalar(conn, BY_ID, (1,))
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    scalar(conn, "SELECT name FROM users WHERE id = %s AND age = %s", str, (1,))
    execute(conn, BY_ID, (1, 2))
    execute(conn, BY_ID, ids)
    scalar(conn, BY_ID, ids)
    scalar(conn, BY_ID.bind((1,)))
    execute(conn, BY_ID, *ids)
```

### Also configured as a helper

```toml
[[tool.sqlty.functions]]
import-path = "sqlty.drivers.psycopg.execute"
query-param = "query"
```

```python
import psycopg
from sqlty.drivers.psycopg import execute

def run(conn: psycopg.Connection) -> None:
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    execute(conn, "SELECT name FROM users WHERE id = %s AND age = %s", (1,))
```

## Rows read from a statement that returns none

`row-type-without-rows` reports each way a driver reads rows from an `INSERT`, `UPDATE` or
`DELETE` without `RETURNING`.

```python
import aiosqlite
import asyncpg
import psycopg
import sqlite3
from sqlty import SQL
from sqlty.drivers.psycopg import execute, scalar

conn = psycopg.connect("")
q = "--sql\nDELETE FROM users WHERE id = %s"
# error: [row-type-without-rows] "`fetchall` reads rows from a statement that returns none"
gone = conn.execute(q, (1,)).fetchall()
cur = conn.cursor()
# error: [row-type-without-rows] "`fetchmany` reads rows from a statement that returns none"
some = cur.execute(q, (1,)).fetchmany(2)
# error: [row-type-without-rows] "iterates the rows of a statement that returns none"
ids = [row for row in cur.execute(q, (1,))]
# error: [row-type-without-rows] "`scalar` reads rows from a statement that returns none"
one = scalar(conn, "--sql\nDELETE FROM users WHERE id = %s", (1,))
# error: [row-type-without-rows] "`fetchone` reads rows from a statement that returns none"
first = execute(conn, "--sql\nDELETE FROM users WHERE id = %s", (1,)).fetchone()
execute(conn, "--sql\nDELETE FROM users WHERE id = %s", (1,))
count = cur.execute(q, (1,)).rowcount

lite = sqlite3.connect("db")
# error: [row-type-without-rows] "`fetchone` reads rows from a statement that returns none"
lone = lite.execute("--sql\nUPDATE users SET age = 1 WHERE id = ?", (1,)).fetchone()

async def main() -> None:
    pg = await asyncpg.connect("")
    # error: [row-type-without-rows] "`fetchrow` reads rows from a statement that returns none"
    await pg.fetchrow("--sql\nDELETE FROM users WHERE id = $1", 1)
    # error: [row-type-without-rows] "`fetchval` reads rows from a statement that returns none"
    await pg.fetchval("--sql\nDELETE FROM users WHERE id = $1", 1)
    # error: [row-type-without-rows] "`fetchmany` reads rows from a statement that returns none"
    await pg.fetchmany("--sql\nDELETE FROM users WHERE id = $1", [(1,), (2,)])
    await pg.fetchrow(SQL[tuple[int]]("--sql\nDELETE FROM users WHERE id = $1 RETURNING id"), 1)
    db = await aiosqlite.connect("db")
    # error: [row-type-without-rows] "`execute_fetchall` reads rows from a statement that returns none"
    await db.execute_fetchall("--sql\nDELETE FROM users WHERE id = ?", (1,))
    # error: [row-type-without-rows] "`fetchone` reads rows from a statement that returns none"
    await (await db.execute("--sql\nDELETE FROM users WHERE id = ?", (1,))).fetchone()
```

## Values for a composite parameter

psycopg sends a tuple as a record and a class registered with `register_composite` as the
composite, so a value for a PostgreSQL composite parameter is compared with the composite's
fields: a tuple literal by its item count and item types, an instance of a row class written in
the module, or a list of them for an array, as [`params-type-mismatch`](../../../docs/reference/rules/params-type-mismatch.md)
compares a class in `P`. A field takes `None`, a `str` the server coerces and any number for a
number. A cast parameter, a scalar and a value of unknown type are not compared.

`schema.sql`:

```sql
CREATE TYPE point2 AS (x INTEGER, y INTEGER);
CREATE TABLE shapes (id INTEGER PRIMARY KEY, p point2, ps point2[]);
```

```python
from dataclasses import dataclass
from typing import Annotated, LiteralString, NamedTuple

import psycopg
from sqlty import SQL


class Point(NamedTuple):
    x: int | None
    y: int | None


@dataclass
class Flat:
    x: int | None


def run(query: Annotated[LiteralString, SQL], params: tuple[object, ...], /) -> None: ...


def save(conn: psycopg.Connection, point: Point, flat: Flat, other: object) -> None:
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", ((1, 2),))
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", ((None, "2"),))
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", (Point(1, 2),))
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", (point,))
    conn.execute("INSERT INTO shapes (id, ps) VALUES (1, %s)", ([point, Point(1, 2)],))
    # error: [param-type-mismatch] "parameter 1: tuple has 3 items but composite point2 has 2 fields"
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", ((1, 2, 3),))
    # error: [param-type-mismatch] "parameter 1: composite point2 field 'y' expects int, got bytes"
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", ((1, b"2"),))
    # error: [param-type-mismatch] "parameter 1: Flat has 1 fields but composite point2 has 2 fields"
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", (Flat(1),))
    # error: [param-type-mismatch] "parameter 1: Flat has 1 fields but composite point2 has 2 fields"
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", (flat,))
    # error: [param-type-mismatch] "parameter 1: Flat has 1 fields but composite point2 has 2 fields"
    conn.execute("INSERT INTO shapes (id, ps) VALUES (1, %s)", ([Flat(1)],))
    # error: [param-type-mismatch] "parameter 'p': Flat has 1 fields but composite point2 has 2 fields"
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %(p)s)", {"p": Flat(1)})
    # error: [param-type-mismatch] "parameter 1: tuple has 1 item but composite point2 has 2 fields"
    run("INSERT INTO shapes (id, p) VALUES (1, %s)", ((1,),))
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s::point2)", ((1, 2, 3),))
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", (other,))
    conn.execute("INSERT INTO shapes (id, p) VALUES (1, %s)", ("(1,2)",))
    conn.execute("INSERT INTO shapes (id, ps) VALUES (1, %s)", ([Flat(1), point],))
```

## A driver call breaks against another schema

`sqlty breaking` sees the queries of driver calls in both directions: a column the new
schema drops, and a NOT NULL column without a default it adds that an `INSERT` leaves out.

`against.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL);
```

```python
import psycopg

conn = psycopg.connect("dbname=x")
# error: [unknown-column] "column `age` does not exist in `users`"
conn.execute("SELECT age FROM users")
# error: [insert-missing-column] "INSERT into `users` leaves out `email`, which is NOT NULL and has no default"
conn.execute("INSERT INTO users (id, name) VALUES (%s, %s)", (1, "a"))
```
