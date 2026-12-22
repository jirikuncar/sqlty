# CockroachDB

`cockroachdb` reads queries as `postgres` does and differs where CockroachDB 26.4 differs
from PostgreSQL: `UPSERT`, `AS OF SYSTEM TIME`, integer width and division, the hidden
`rowid`, its own functions and PostgreSQL syntax it rejects.

`schema.sql`:

```sql
CREATE TABLE users (
    id INT PRIMARY KEY DEFAULT unique_rowid(),
    name STRING NOT NULL,
    nick STRING,
    score INT DEFAULT 0,
    created TIMESTAMPTZ NOT NULL DEFAULT now(),
    tags STRING[]
);
CREATE TABLE events (n SERIAL, s SMALLSERIAL, body STRING NOT NULL);
```

```toml
[tool.sqlty]
dialect = "cockroachdb"
schema = "schema.sql"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

## Types

`INT` and every `SERIAL` are eight bytes, `STRING` is `TEXT`, an integer literal is `BIGINT` and
dividing two integers gives a `DECIMAL`.

```sql
SELECT id, name, nick, tags, 1 AS one, id / 2 AS half FROM users
-- columns: id: int (BIGINT)
-- columns: name: str (TEXT)
-- columns: nick: str | None (TEXT)
-- columns: tags: list[str] | None (ARRAY<TEXT>)
-- columns: one: int (BIGINT)
-- columns: half: decimal.Decimal (DECIMAL)
-- rules: id: - / -
-- rules: name: - / -
-- rules: nick: - / -
-- rules: tags: - / -
-- rules: one: - / -
-- rules: half: cockroachdb.arithmetic.integer-division / cockroachdb.arithmetic.integer-division
```

A table without a primary key has a hidden `rowid`, which `*` leaves out.

```sql
SELECT rowid, n, s FROM events
-- columns: rowid: int (BIGINT)
-- columns: n: int (BIGINT)
-- columns: s: int (BIGINT)

SELECT * FROM events
-- columns: n: int (BIGINT)
-- columns: s: int (BIGINT)
-- columns: body: str (TEXT)
```

## `UPSERT`

`UPSERT INTO` returns rows with `RETURNING`. A column it leaves out keeps the stored value
of an existing row, so its default proves nothing.

```sql
UPSERT INTO users (id, name) VALUES ($1, $2) RETURNING id, created, score
-- columns: id: int (BIGINT)
-- columns: created: datetime.datetime (TIMESTAMPTZ)
-- columns: score: int | None (BIGINT)
-- params: 1: int (BIGINT) NOT NULL
-- params: 2: str (TEXT) NOT NULL

WITH x AS (UPSERT INTO users (id, name) VALUES ($1, $2) RETURNING id) SELECT id FROM x
-- columns: id: int (BIGINT)
-- params: 1: int (BIGINT) NOT NULL
-- params: 2: str (TEXT) NOT NULL
```

## `AS OF SYSTEM TIME`

A historical read of a top-level `SELECT` has the types of the same query without it.

```sql
SELECT id, name FROM users AS OF SYSTEM TIME '-10s' WHERE id = $1
-- columns: id: int (BIGINT)
-- columns: name: str (TEXT)

SELECT u.id FROM users AS u AS OF SYSTEM TIME follower_read_timestamp()
-- columns: id: int (BIGINT)

SELECT id FROM users AS OF SYSTEM TIME '-10s'::INTERVAL WHERE id IN (SELECT 1 UNION SELECT 2)
-- columns: id: int (BIGINT)

SELECT id FROM users AS OF SYSTEM TIME INTERVAL '-10s' ORDER BY id
-- columns: id: int (BIGINT)
```

```python
from sqlty import SQL

# error: [rejected-query] "CockroachDB takes `AS OF SYSTEM TIME` only on a top-level statement"
a = SQL("--sql\nSELECT n FROM (SELECT id AS n FROM users AS OF SYSTEM TIME '-10s') AS t")
# error: [rejected-query] "CockroachDB takes `AS OF SYSTEM TIME` only on a top-level statement"
b = SQL("--sql\nSELECT id FROM users UNION ALL SELECT id FROM users AS OF SYSTEM TIME '-10s'")
```

## Functions

A function is typed by CockroachDB's catalog: `length` is `BIGINT` and `extract` a `float`,
where PostgreSQL gives `INT` and `NUMERIC`. A function only CockroachDB has is typed; one
only PostgreSQL has is unknown.

```sql
SELECT length(name) AS len, extract(year FROM created) AS y, unique_rowid() AS a, cluster_logical_timestamp() AS b, to_english(id) AS c, gen_random_uuid() AS d, coalesce(nick, name) AS e FROM users
-- columns: len: int (BIGINT)
-- columns: y: float (DOUBLE)
-- columns: a: int (BIGINT)
-- columns: b: decimal.Decimal (DECIMAL)
-- columns: c: str (TEXT)
-- columns: d: uuid.UUID (UUID)
-- columns: e: str (TEXT)
```

```python
from sqlty import SQL

# error: [unknown-function] "function `regexp_count` is not known to sqlty, so its result is untyped"
a = SQL("--sql\nSELECT regexp_count(name, 'a') AS x FROM users")
# error: [unknown-function] "function `date_bin` is not known to sqlty, so its result is untyped"
b = SQL("--sql\nSELECT date_bin('1 hour', created, now()) AS x FROM users")
c = SQL("--sql\nSELECT concat(name, 'a', 'b') AS a, greatest(1, 2, 3) AS b, num_nulls() AS c, json_build_object('a', 1, 'b', id) AS d FROM users")
```

## PostgreSQL syntax CockroachDB rejects

```python
from sqlty import SQL

# error: [rejected-query] "CockroachDB has no `MERGE`; use UPSERT or INSERT ... ON CONFLICT"
a = SQL("--sql\nMERGE INTO users u USING users s ON u.id = s.id WHEN MATCHED THEN DELETE")
# error: [rejected-query] "CockroachDB has no `JSON_TABLE`"
b = SQL("--sql\nSELECT jt.x FROM JSON_TABLE('[]'::jsonb, '$[*]' COLUMNS (x INT PATH '$.x')) AS jt")
# error: [rejected-query] "CockroachDB has no `TABLESAMPLE`"
c = SQL("--sql\nSELECT id FROM users TABLESAMPLE SYSTEM (10)")
# error: [rejected-query] "CockroachDB cannot match CASE types BIGINT and TEXT"
d = SQL("--sql\nSELECT CASE WHEN id > 1 THEN id ELSE name END AS x FROM users")
```

## Names

Names are checked as in PostgreSQL.

```python
from sqlty import SQL

# error: [unknown-column] "column `nope` does not exist in `users`"
a = SQL("--sql\nSELECT nope FROM users")
```

## Drivers

The drivers that connect to PostgreSQL connect to CockroachDB, and their calls are checked
the same.

```python
import asyncpg
import psycopg
from django.db import connection
from sqlalchemy import Connection, text


async def find(sql: Connection) -> None:
    with psycopg.connect("dbname=x") as conn:
        # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
        conn.execute("SELECT name FROM users WHERE id = %s", (b"1",))
        conn.execute("SELECT name FROM users WHERE id = %s", (1,))
    pool = await asyncpg.connect("postgres://x")
    # error: [param-type-mismatch] "parameter 1 expects int, got str"
    await pool.fetch("SELECT name FROM users WHERE id = $1", "1")
    await pool.fetch("SELECT name FROM users WHERE id = $1", 1)
    # error: [extra-param] "call passes extra parameter 'idd'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    sql.execute(text("SELECT name FROM users WHERE id = :id"), {"idd": 1})
    sql.execute(text("SELECT name FROM users WHERE id = :id"), {"id": 1})
    with connection.cursor() as cursor:
        # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
        cursor.execute("SELECT name FROM users WHERE id = %s", [1, 2])
```

### `driver = "asyncpg"`

asyncpg loads CockroachDB's `JSONB` as text and bit strings as its own class, as it does
PostgreSQL's.

```toml
[tool.sqlty]
driver = "asyncpg"
```

```sql
SELECT '{"a": 1}'::JSONB AS doc, B'101' AS bits, gen_random_uuid() AS u
-- columns: doc: str (JSONB)
-- columns: bits: asyncpg.BitString (BIT)
-- columns: u: uuid.UUID (UUID)
```

### Parameters sent untyped

asyncpg sends parameters untyped. CockroachDB takes the type of the column a parameter is
stored in, where PostgreSQL makes a shifted one an `interval` and one of a sub-SELECT
`text`. A shifted parameter compared with a timestamp is an `interval` in both.

`schema.sql`:

```sql
CREATE TABLE keys (id INT PRIMARY KEY, created_at TIMESTAMPTZ NOT NULL, name STRING, age INT);
```

```python
import datetime

import asyncpg


async def main(now: datetime.datetime) -> None:
    conn = await asyncpg.connect("postgres://x")
    # error: [param-type-mismatch] "parameter 1 is an `interval` to CockroachDB, as asyncpg sends it untyped, so it cannot stand for a `timestamptz`: cast it, `$1::timestamptz`"
    await conn.execute("DELETE FROM keys WHERE created_at < $1 - INTERVAL '3 months'", now)
    await conn.execute("DELETE FROM keys WHERE created_at < $1::timestamptz - INTERVAL '3 months'", now)
    await conn.execute("INSERT INTO keys (id, created_at) VALUES (1, $1 + INTERVAL '1 day')", now)
    await conn.execute("UPDATE keys SET created_at = $1 - INTERVAL '1 day' WHERE id = 1", now)
    await conn.execute("UPDATE keys SET (name, age) = (SELECT $1, $2) WHERE id = 1", "a", 1)
    # error: [param-type-mismatch] "parameter 1 expects datetime.datetime, got str"
    await conn.execute("UPDATE keys SET created_at = $1 - INTERVAL '1 day' WHERE id = 1", "now")
```
