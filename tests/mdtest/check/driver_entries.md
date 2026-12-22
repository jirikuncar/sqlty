# Driver calls match the entries of their definitions

Each call of a driver definition (`rust/crates/sqlty-drivers/drivers/python/`) is matched by
its method or function, and reported with the entry's id.

## psycopg

```python
import psycopg
from sqlty.drivers.psycopg import execute, scalar

conn = psycopg.connect("")
cur = conn.cursor()
cur.execute("SELECT 1 WHERE 1 = %s", (1,))
cur.executemany("SELECT 1 WHERE 1 = %s", [(1,), (2,)])
execute(conn, "SELECT 1 WHERE 1 = %s", (1,))
scalar(conn, "SELECT 1 WHERE 1 = %s", int, (1,))
# drivers: 6 python.psycopg.execute
# drivers: 7 python.psycopg.executemany
# drivers: 7 python.psycopg.executemany
# drivers: 8 python.psycopg.helper-execute
# drivers: 9 python.psycopg.helper-scalar
```

## asyncpg

```python
import asyncpg
from sqlty.drivers import asyncpg as helpers


async def run() -> None:
    pool = await asyncpg.create_pool("")
    conn = await pool.acquire()
    await conn.execute("SELECT $1::int", 1)
    await conn.fetch("SELECT $1::int", 1)
    await conn.fetchrow("SELECT $1::int", 1)
    await conn.fetchval("SELECT $1::int", 1)
    await conn.executemany("SELECT $1::int", [(1,), (2,)])
    await conn.fetchmany("SELECT $1::int", [(1,), (2,)])
    await helpers.execute(conn, "SELECT $1::int", 1)
    await helpers.fetch(conn, "SELECT $1::int", 1)
    await helpers.fetchrow(conn, "SELECT $1::int", 1)
    await helpers.fetchval(conn, "SELECT $1::int", 1)
# drivers: 8 python.asyncpg.execute
# drivers: 9 python.asyncpg.fetch
# drivers: 10 python.asyncpg.fetchrow
# drivers: 11 python.asyncpg.fetchval
# drivers: 12 python.asyncpg.executemany
# drivers: 12 python.asyncpg.executemany
# drivers: 13 python.asyncpg.fetchmany
# drivers: 13 python.asyncpg.fetchmany
# drivers: 14 python.asyncpg.helper-execute
# drivers: 15 python.asyncpg.helper-fetch
# drivers: 16 python.asyncpg.helper-fetchrow
# drivers: 17 python.asyncpg.helper-fetchval
```

## sqlite3

```python
import sqlite3

conn = sqlite3.connect("app.db")
conn.execute("SELECT ?", (1,))
cur = conn.cursor()
cur.executemany("SELECT ?", [(1,), (2,)])
# drivers: 4 python.sqlite3.execute
# drivers: 6 python.sqlite3.executemany
# drivers: 6 python.sqlite3.executemany
```

## aiosqlite

```python
import aiosqlite


async def run() -> None:
    db = await aiosqlite.connect("app.db")
    await db.execute("SELECT ?", (1,))
    await db.execute_fetchall("SELECT ?", parameters=(1,))
    await db.execute_insert("SELECT ?", (1,))
    await db.executemany("SELECT ?", [(1,), (2,)])
# drivers: 6 python.aiosqlite.execute
# drivers: 7 python.aiosqlite.execute-fetchall
# drivers: 8 python.aiosqlite.execute-insert
# drivers: 9 python.aiosqlite.executemany
# drivers: 9 python.aiosqlite.executemany
```

## rustmy

```python
import rustmy
from sqlty.drivers.rustmy import execute, scalar_async

conn = rustmy.connect()
cur = conn.cursor()
cur.execute("SELECT %s", 1)
cur.executemany("SELECT %s", seq_of_args=[(1,), (2,)])
execute(conn, "SELECT %s", (1,))


async def run(pool: rustmy.aio.Pool) -> None:
    await scalar_async(await pool.acquire(), "SELECT %s", int, (1,))
# drivers: 6 python.rustmy.execute
# drivers: 7 python.rustmy.executemany
# drivers: 7 python.rustmy.executemany
# drivers: 8 python.rustmy.helper-execute
# drivers: 12 python.rustmy.helper-scalar
```

## Django

```python
from django.db import connections

from app.models import User

with connections["default"].cursor() as cursor:
    cursor.execute("SELECT %s", [1])
    cursor.executemany("SELECT %s", param_list=[[1], [2]])
User.objects.raw("SELECT id FROM users WHERE id = %s", [1])
# drivers: 6 python.django.execute
# drivers: 7 python.django.executemany
# drivers: 7 python.django.executemany
# drivers: 8 python.django.raw
```

## SQLAlchemy

```python
from sqlalchemy import text
from sqlalchemy.orm import Session


def run(session: Session) -> None:
    session.execute(text("SELECT :id"), params={"id": 1})
    session.scalar(text("SELECT :id"), params={"id": 1})
    session.scalars(text("SELECT :id"), params={"id": 1})
    session.stream(text("SELECT :id"), params={"id": 1})
    session.stream_scalars(text("SELECT :id"), params={"id": 1})
# drivers: 6 python.sqlalchemy.execute-text
# drivers: 7 python.sqlalchemy.execute-text
# drivers: 8 python.sqlalchemy.execute-text
# drivers: 9 python.sqlalchemy.execute-text
# drivers: 10 python.sqlalchemy.execute-text
```

## `sqlty.drivers.sqlalchemy`

```python
from sqlalchemy import Connection
from sqlty.drivers.sqlalchemy import execute, scalar


def run(conn: Connection) -> None:
    execute(conn, "SELECT :id", {"id": 1})
    scalar(conn, "SELECT :id", {"id": 1})
# drivers: 6 python.sqlalchemy.helper-execute
# drivers: 7 python.sqlalchemy.helper-scalar
```

## A method another driver declares

A receiver's method is a call only when its own driver declares it: `fetchval` is asyncpg's.

```python
import sqlite3

conn = sqlite3.connect("")
conn.fetchval("SELECT 1")
conn.execute("SELECT ?", (1,))
# drivers: 5 python.sqlite3.execute
```
