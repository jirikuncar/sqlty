# first-row-of-many

`first-row-of-many` reports a call that reads the first row of a query not proven to
return at most one.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
first-row-of-many = "warn"
```

`schema.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL UNIQUE, team_id BIGINT, name TEXT NOT NULL);
CREATE TABLE memberships (user_id BIGINT NOT NULL, team_id BIGINT NOT NULL, PRIMARY KEY (user_id, team_id));
```

## psycopg cursor

```python
import psycopg

conn = psycopg.connect("")
cur = conn.cursor()
# error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
cur.execute("SELECT name FROM users WHERE team_id = %s", (1,)).fetchone()
cur.execute("SELECT name FROM users WHERE id = %s", (1,)).fetchone()
cur.execute("SELECT name FROM users ORDER BY id LIMIT 1").fetchone()
cur.execute("SELECT count(*) FROM users").fetchone()
cur.execute("SELECT 1 FROM memberships WHERE user_id = %s AND team_id = %s", (1, 2)).fetchone()
# error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
cur.execute("SELECT 1 FROM memberships WHERE user_id = %s", (1,)).fetchone()
cur.execute("SELECT name FROM users WHERE team_id = %s", (1,)).fetchall()
cur.execute("SELECT name FROM users").fetchone()  # sqlty: ignore[first-row-of-many]
```

## A unique column added later

`schema.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT NOT NULL);
ALTER TABLE users ADD COLUMN email TEXT UNIQUE;
```

```python
import psycopg

conn = psycopg.connect("")
cur = conn.cursor()
cur.execute("SELECT name FROM users WHERE email = %s", ("a",)).fetchone()
# error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
cur.execute("SELECT name FROM users WHERE name = %s", ("a",)).fetchone()
```

## sqlite3

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
import sqlite3

conn = sqlite3.connect("app.db")
# error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
conn.execute("SELECT name FROM users WHERE name = ?", ("a",)).fetchone()
conn.execute("SELECT name FROM users WHERE email = ?", ("a",)).fetchone()
```

## A unique index of another collation

SQLite: `a` and `A` are two values of the index and one of the comparison.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT COLLATE NOCASE);
CREATE UNIQUE INDEX users_name ON users (name COLLATE BINARY);
```

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
import sqlite3

conn = sqlite3.connect("app.db")
# error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
conn.execute("SELECT id FROM users WHERE name = ?", ("a",)).fetchone()
```

## Bundled scalar

```python
from typing import Any

from sqlty import SQL
from sqlty.drivers.psycopg import scalar


def first(conn: Any) -> str:
    # error: [first-row-of-many] "`scalar` reads the first row of a query that can return many"
    return scalar(conn, SQL[tuple[str]]("--sql\nSELECT name FROM users"))


def count(conn: Any) -> int:
    return scalar(conn, SQL[tuple[int]]("--sql\nSELECT count(*)::INT FROM users"))
```

## asyncpg

```python
import asyncpg


async def run() -> None:
    conn = await asyncpg.connect("")
    # error: [first-row-of-many] "`fetchrow` reads the first row of a query that can return many"
    await conn.fetchrow("SELECT name FROM users WHERE name = $1", "a")
    # error: [first-row-of-many] "`fetchval` reads the first row of a query that can return many"
    await conn.fetchval("SELECT id FROM users")
    await conn.fetchrow("SELECT name FROM users WHERE email = $1", "a")
    await conn.fetch("SELECT name FROM users")
```

## Bundled asyncpg

```python
from typing import Any

from sqlty import SQL
from sqlty.drivers.asyncpg import fetchrow, fetchval


async def run(conn: Any) -> None:
    # error: [first-row-of-many] "`fetchval` reads the first row of a query that can return many"
    await fetchval(conn, SQL[tuple[int]]("--sql\nSELECT id FROM users"))
    await fetchrow(conn, SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = $1"), 1)
```

## rustmy

```toml
[tool.sqlty]
dialect = "mysql"
```

```python
import rustmy
from sqlty import SQL
from sqlty.drivers.rustmy import scalar

with rustmy.connect(host="localhost", database="app") as conn:
    with conn.cursor() as cur:
        # error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
        cur.execute("SELECT name FROM users WHERE name = %s", ("a",)).fetchone()
        cur.execute("SELECT name FROM users WHERE id = %s", (1,)).fetchone()
    # error: [first-row-of-many] "`scalar` reads the first row of a query that can return many"
    scalar(conn, SQL[tuple[str]]("-- sql\nSELECT name FROM users"))
```

## Grouped by a fixed column

```python
import psycopg

conn = psycopg.connect("")
conn.execute("SELECT team_id, count(*) FROM users WHERE team_id = %s GROUP BY team_id", (1,)).fetchone()
# error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
conn.execute("SELECT team_id, count(*) FROM users GROUP BY team_id").fetchone()
conn.execute("SELECT count(*) FROM users WHERE id = %s GROUP BY ROLLUP (team_id)", (1,)).fetchone()
```

## aiosqlite awaited cursor

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
import aiosqlite


async def run() -> None:
    db = await aiosqlite.connect("")
    # error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
    await (await db.execute("SELECT name FROM users", ())).fetchone()
    await (await db.execute("SELECT name FROM users WHERE id = ?", (1,))).fetchone()
    await (await db.execute("SELECT name FROM users WHERE rowid = ?", (1,))).fetchone()
```

## Unknown keys are not reported

```python
import psycopg

conn = psycopg.connect("")
# error: [unknown-table]
conn.execute("SELECT x FROM missing WHERE y = %s", (1,)).fetchone()
conn.execute("WITH u AS (SELECT name FROM users) SELECT name FROM u").fetchone()
conn.execute("SELECT name FROM users UNION SELECT email FROM users").fetchone()
```
