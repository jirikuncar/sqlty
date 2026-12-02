# Class row types run by a driver method

A driver method returns rows of its own: psycopg, sqlite3 and aiosqlite tuples, asyncpg
`Record`s. A query whose row type is a class reports [`tuple-rows`](../../../docs/reference/rules/tuple-rows.md)
there.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

## Each driver

```python
import aiosqlite
import asyncpg
import psycopg
import sqlite3
from dataclasses import dataclass
from typing import NamedTuple, TypedDict

import sqlty
from sqlty import SQL


class UserRow(NamedTuple):
    id: int
    name: str


class UserDict(TypedDict):
    id: int
    name: str


@dataclass
class User:
    id: int
    name: str


users = SQL[UserRow]("--sql\nSELECT id, name FROM users")
dicts = SQL[UserDict]("--sql\nSELECT id, name FROM users")
by_id = sqlty.SQL[User, tuple[int]]("--sql\nSELECT id, name FROM users WHERE id = %s")

conn = psycopg.connect("dbname=x")
cur = conn.cursor()
# error: [tuple-rows] "psycopg returns tuples here, not `UserRow` rows: run the query with `sqlty.drivers.psycopg.execute`"
cur.execute(users)
# error: [tuple-rows] "psycopg returns tuples here, not `UserDict` rows: run the query with `sqlty.drivers.psycopg.execute`"
conn.execute(dicts)
# error: [tuple-rows] "psycopg returns tuples here, not `User` rows: run the query with `sqlty.drivers.psycopg.execute`"
conn.execute(SQL[User]("--sql\nSELECT id, name FROM users"))
# error: [tuple-rows] "psycopg returns tuples here, not `User` rows: run the query with `sqlty.drivers.psycopg.execute`"
conn.execute(by_id, (1,))

lite = sqlite3.connect("x.db")
# error: [tuple-rows] "sqlite3 returns tuples here, not `UserRow` rows: run the query with a `row_factory`"
lite.execute(users)


async def run():
    pg = await asyncpg.connect()
    # error: [tuple-rows] "asyncpg returns `asyncpg.Record`s here, not `UserRow` rows: run the query with `sqlty.drivers.asyncpg.fetch`"
    await pg.fetch(users)
    # error: [tuple-rows] "asyncpg returns `asyncpg.Record`s here, not `User` rows: run the query with `sqlty.drivers.asyncpg.fetch`"
    await pg.fetchrow(by_id, 1)
    # error: [tuple-rows] "asyncpg returns `asyncpg.Record`s here, not `User` rows: run the query with `sqlty.drivers.asyncpg.fetch`"
    await pg.fetchmany(by_id, [(1,), (2,)])
    async with aiosqlite.connect("x.db") as db:
        # error: [tuple-rows] "aiosqlite returns tuples here, not `UserDict` rows: run the query with a `row_factory`"
        await db.execute_fetchall(dicts)
```

## Rows that fit

A `tuple[...]` or `Any` row type, a tuple alias, the `sqlty.drivers` helpers,
`executemany` and asyncpg's `execute` and `fetchval`, which return no rows, are not reported.

```python
import asyncpg
import psycopg
from typing import Any, NamedTuple

from sqlty import SQL
from sqlty.drivers.psycopg import execute


class UserRow(NamedTuple):
    id: int
    name: str


Pair = tuple[int, str]
type Both = Pair
users = SQL[UserRow]("--sql\nSELECT id, name FROM users")
pairs = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
loose = SQL[Any]("--sql\nSELECT id, name FROM users")
add = SQL[UserRow]("--sql\nINSERT INTO users (id, name) VALUES (%s, %s) RETURNING id, name")

conn = psycopg.connect("dbname=x")
conn.execute(pairs)
conn.execute(loose)
conn.execute(SQL[Pair]("--sql\nSELECT id, name FROM users"))
conn.execute(SQL[Both]("--sql\nSELECT id, name FROM users"))
execute(conn, users)
conn.cursor().executemany(add, [(1, "a")])


async def run():
    pg = await asyncpg.connect()
    await pg.execute(users)
    await pg.fetchval(users)
# error:
```

## A module that sets a row factory

`row_factory` or asyncpg's `record_class` anywhere in the module turns the rule off there,
since a connection may then build the class.

```python
import psycopg
from psycopg.rows import class_row
from typing import NamedTuple

from sqlty import SQL


class UserRow(NamedTuple):
    id: int
    name: str


users = SQL[UserRow]("--sql\nSELECT id, name FROM users")
conn = psycopg.connect("dbname=x")
conn.cursor(row_factory=class_row(UserRow)).execute(users)
# error:
```
