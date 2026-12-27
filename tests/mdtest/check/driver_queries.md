# Queries of driver calls

The query of a driver call is read as the query of a helper call is: a literal, a name
bound to one, a `psycopg.sql` composition, a concatenation or variants. A query it cannot
read is reported as a helper's is.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.rules]
dynamic-query = "warn"
```

## A composition

```python
from typing import Any

from psycopg import AsyncConnection, sql


async def composed(conn: AsyncConnection[Any]) -> None:
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await conn.execute(sql.SQL("SELECT {} FROM users").format(sql.Identifier("nope")))


async def joined(conn: AsyncConnection[Any]) -> None:
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await conn.execute(sql.SQL(", ").join([sql.SQL("SELECT id"), sql.SQL("nope FROM users")]))


async def unmodelled(conn: AsyncConnection[Any], column: str) -> None:
    # error: [unchecked-query]
    await conn.execute(sql.SQL("SELECT {} FROM users").format(sql.SQL(column)))
```

## A concatenation

```python
from typing import Any

from psycopg import AsyncConnection

WHERE = " WHERE nope = %s"


async def joined(conn: AsyncConnection[Any]) -> None:
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await conn.execute("DELETE FROM users" + WHERE, (1,))
```

## Variants

Each variant is checked, its parameters too.

```python
from typing import Any, LiteralString

from psycopg import AsyncConnection, sql


async def branches(conn: AsyncConnection[Any], by_name: bool) -> None:
    cond: LiteralString
    if by_name:
        cond = "nope = %s"
    else:
        cond = "id = %s"
    # error: [unknown-column] "(variant: line 9)"
    await conn.execute("DELETE FROM users WHERE " + cond, (1,))


async def params(conn: AsyncConnection[Any], both: bool) -> None:
    cond: LiteralString = "id = %s AND name = %s" if both else "id = %s"
    # error: [param-count-mismatch] "(variant: line 16)"
    await conn.execute("DELETE FROM users WHERE " + cond, (1,))


async def inline(conn: AsyncConnection[Any], by_name: bool) -> None:
    # error: [unknown-column] "(variant: line 21)"
    await conn.execute(sql.SQL("SELECT {} FROM users").format(sql.SQL("nope") if by_name else sql.SQL("id")))
```

## A query it cannot read

A parameter, an f-string or the result of an unknown call is reported, as for a helper.

```python
from typing import Any

from psycopg import AsyncConnection


async def passed(conn: AsyncConnection[Any], query: str) -> None:
    # error: [dynamic-query]
    await conn.execute(query)


async def formatted(conn: AsyncConnection[Any], column: str) -> None:
    # error: [dynamic-query]
    await conn.execute(f"SELECT {column} FROM users")


async def built(conn: AsyncConnection[Any]) -> None:
    # error: [dynamic-query]
    await conn.execute(make_query())
```

## A row type of `Any` does not opt out

The `Any` of `Connection[Any]` is the row factory, not a declared row, so it is no opt-out
of `unchecked-query` as `SQL[Any]` is for a helper.

```python
from typing import Any

import psycopg
from psycopg import sql


def find(conn: psycopg.Connection[Any], column: str) -> Any:
    # error: [unchecked-query]
    return conn.execute(sql.SQL("SELECT {} FROM users").format(sql.SQL(column))).fetchall()
```

## A name bound again in a comprehension, a `lambda` or a class body

A name a comprehension or a `lambda` binds is neither the query nor the connection around it.
A class body reads the names it binds, and its comprehensions and `lambda`s do not. A name
declared `global` is the module's.

```python
from sqlite3 import Connection

def lambdas(conn: Connection) -> None:
    q = "SELECT missing FROM users"
    # error: [dynamic-query]
    (lambda q: conn.execute(q))("SELECT id FROM users")
    (lambda conn: conn.execute(q))(None)
    # error: [unknown-column]
    (lambda other: conn.execute(q))(None)
    # error: [unknown-column]
    (lambda q=conn.execute(q): q)()

def comprehensions(conn: Connection, queries: list[str]) -> None:
    q = "SELECT missing FROM users"
    # error: [dynamic-query]
    [conn.execute(q) for q in queries]
    # error: [unknown-column]
    [q for q in conn.execute(q)]

def class_body(conn: Connection) -> None:
    q = "SELECT missing FROM users"
    class Holder:
        q = "SELECT absent FROM users"
        # error: [unknown-column] "column `absent` does not exist in `users`"
        rows = conn.execute(q)
        # error: [unknown-column] "column `missing` does not exist in `users`"
        later = lambda: conn.execute(q)
        def method(self) -> None:
            # error: [unknown-column] "column `missing` does not exist in `users`"
            conn.execute(q)

q = "SELECT absent FROM users"

def module_name(conn: Connection) -> None:
    q = "SELECT missing FROM users"
    def nested() -> None:
        global q
        # error: [unknown-column] "column `absent` does not exist in `users`"
        conn.execute(q)

def reused(conn: Connection, conns: list[object]) -> None:
    p = "SELECT missing FROM users"
    names = [0 for conn in conns for p in conns]
    # error: [unknown-column]
    conn.execute(p)
    class Holder:
        names = [0 for conn in conns for p in conns]
        # error: [unknown-column]
        conn.execute(p)
```

A name the class body binds only later is still the module's.

```python
import sqlite3

conn = sqlite3.connect("")
q = "SELECT missing FROM users"

class Later:
    # error: [unknown-column] "column `missing` does not exist in `users`"
    rows = conn.execute(q)
    q = "SELECT absent FROM users"
    # error: [unknown-column] "column `absent` does not exist in `users`"
    conn = conn.execute(q)

class Cursor:
    conn = conn.cursor()
    # error: [unknown-column] "column `missing` does not exist in `users`"
    q = conn.execute(q)

class Extended:
    # error: [unknown-column] "column `missing` does not exist in `users`"
    rows = conn.execute(q)
    q += " WHERE id = 1"

def owned(conn: sqlite3.Connection) -> None:
    q = "SELECT absent FROM users"
    class Holder:
        nonlocal q
        # error: [unknown-column] "column `absent` does not exist in `users`"
        rows = conn.execute(q)
        q = "SELECT id FROM users"
        more = conn.execute(q)
```

A cursor keeps the connection of the scope that made it.

```python
import sqlite3

conn = sqlite3.connect("")

def class_body(db: sqlite3.Connection) -> None:
    cur = db.cursor()
    class Holder:
        db = db
        # error: [unknown-column]
        rows = cur.execute("SELECT missing FROM users")

def nested(conn: sqlite3.Connection) -> None:
    cur = conn.cursor()
    def parameter(conn: object) -> None:
        # error: [unknown-column]
        cur.execute("SELECT missing FROM users")

def untyped(conn) -> None:
    cur = conn.cursor()
    class Holder:
        conn = None
        rows = cur.execute("SELECT missing FROM users")
    def inner() -> None:
        global conn
        cur.execute("SELECT missing FROM users")
```

## Every driver

sqlite3, asyncpg, `executemany`, SQLAlchemy `text()` and a Django cursor read the query the
same way. SQLAlchemy and Django are known by the call, not by the receiver's annotation.

```python
import sqlite3

import asyncpg
from django.db import connection
from sqlalchemy import text
from sqlalchemy.orm import Session

COLUMN = "nope"


def lite() -> None:
    conn = sqlite3.connect("app.db")
    # error: [unknown-column] "column `nope` does not exist in `users`"
    conn.execute("SELECT " + COLUMN + " FROM users")


async def pooled() -> None:
    conn = await asyncpg.connect("postgres://x")
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await conn.fetch("SELECT " + COLUMN + " FROM users")
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await conn.executemany("UPDATE users SET name = $1 WHERE " + COLUMN + " = $2", [("a", 1)])


def alchemy(session: Session) -> None:
    # error: [unknown-column] "column `nope` does not exist in `users`"
    session.execute(text("SELECT " + COLUMN + " FROM users"))


def django() -> None:
    with connection.cursor() as cursor:
        # error: [unknown-column] "column `nope` does not exist in `users`"
        cursor.execute("SELECT " + COLUMN + " FROM users")
```

## The query parameter of a helper

A driver call that runs the query parameter of the helper it is in, annotated `SQL` or
named by `[[functions]]` `query-param`, is neither reported nor counted: each call of the
helper is.

```toml
[[tool.sqlty.functions]]
import-path = "db.fetch_value"
query-param = "query"
```

`db.py`:

```python
from typing import Annotated, Any, LiteralString

from psycopg import AsyncConnection

from sqlty import SQL


async def fetch_value(conn: AsyncConnection[Any], query: str) -> Any:
    # error:
    return await (await conn.execute(query)).fetchone()


async def fetch_all(conn: AsyncConnection[Any], query: Annotated[LiteralString, SQL]) -> Any:
    return await (await conn.execute(query)).fetchall()
```

```python
from typing import Any

from psycopg import AsyncConnection

from db import fetch_all, fetch_value


async def run(conn: AsyncConnection[Any]) -> None:
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await fetch_value(conn, "SELECT nope FROM users")
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await fetch_all(conn, "SELECT nope FROM users")
```

## Receivers that are not evident are not driver calls

```python
def remove(db, query: str) -> None:
    db.execute(query)
    db.execute("DELETE FROM users WHERE nope = 1")
```

## A composition breaks against another schema

`against.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
```

```python
from typing import Any

from psycopg import AsyncConnection, sql


async def read(conn: AsyncConnection[Any]) -> None:
    # error: [unknown-column] "column `name` does not exist in `users`"
    await conn.execute(sql.SQL("SELECT {} FROM users").format(sql.Identifier("name")))


async def add(conn: AsyncConnection[Any]) -> None:
    # error: [insert-missing-column] "INSERT into `users` leaves out `email`, which is NOT NULL and has no default"
    await conn.execute(sql.SQL("INSERT INTO {} (id) VALUES (%s)").format(sql.Identifier("users")), (1,))
```
