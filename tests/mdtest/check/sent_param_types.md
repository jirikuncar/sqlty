# Parameters whose type the driver sends

psycopg sends a `UUID`, a `date` or a number with its PostgreSQL type, so the server knows
the parameter's type before it reads the query. A cast of the parameter then converts it, and
an operator is chosen for that type.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
stale-rewrite = "ignore"

[[tool.sqlty.functions]]
import-path = "db.run"
query-param = "query"
```

`schema.sql`:

```sql
CREATE TABLE totals (n int NOT NULL);
CREATE TABLE events (id UUID PRIMARY KEY, user_id UUID NOT NULL, state JSONB NOT NULL, day DATE NOT NULL, at TIMESTAMPTZ NOT NULL, name TEXT NOT NULL, n INTEGER NOT NULL, tmz TIMETZ NOT NULL, span INTERVAL NOT NULL);
```

`db.py`:

```python
from typing import LiteralString

def run(query: LiteralString, **params: object) -> None: ...
```

## A cast converts the sent type

```python
from datetime import date, datetime, time, timedelta
from decimal import Decimal
from uuid import UUID

from db import run

def f(u: UUID, d: date, t: datetime, tm: time, td: timedelta, i: int, x: Decimal, y: float, b: bool) -> None:
    run("SELECT id FROM events WHERE state ? (%(u)s::text) AND user_id = %(u)s", u=u)
    run("SELECT id FROM events WHERE (%(u)s)::varchar = name OR %(u)s IS NULL OR user_id IN (%(u)s)", u=u)
    run("SELECT id FROM events WHERE %(d)s::text = name OR day = %(d)s", d=d)
    run("SELECT id FROM events WHERE %(t)s::text = name OR at > %(t)s", t=t)
    run("SELECT id FROM events WHERE %(t)s::text = name OR at::time > %(t)s", t=tm)
    run("SELECT id FROM events WHERE %(t)s::text = name OR now() - at > %(t)s", t=td)
    run("SELECT id FROM events WHERE %(i)s::text = name OR n = %(i)s", i=i)
    run("SELECT id FROM events WHERE %(i)s::text = name OR n = %(i)s", i=x)
    run("SELECT id FROM events WHERE %(i)s::text = name OR n = %(i)s", i=y)
    run("SELECT id FROM events WHERE %(b)s::text = name OR (n > 1) = %(b)s", b=b)
    # error:
```

## An operator is chosen for the sent type

The other operand types a parameter only when the driver sends it untyped.

```python
from datetime import date, timedelta

from db import run

def f(d: date, td: timedelta) -> None:
    run("SELECT id FROM events WHERE day > %(d)s - 7", d=d)
    run("SELECT id FROM events WHERE day > 7 + %(d)s", d=d)
    run("SELECT id FROM events WHERE day > %(d)s - 7 AND day = %(d)s", d=d)
    run("SELECT %(d)s - 7 AS week_before", d=d)
    run("SELECT 2 * %(td)s AS twice", td=td)
    # error:
```

## A use with no operator for the sent type

Each parameter is judged on its own, so one that fits hides nothing about another.

```python
from datetime import date, datetime

from db import run

def f(d: date, t: datetime, i: int) -> None:
    # error: [rejected-query] "PostgreSQL has no operator UUID = INT"
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    run("SELECT id FROM events WHERE user_id = 1 OR %(u)s::text = name OR user_id = %(u)s", u=i)
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    run("SELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s", u=i)
    # error: [param-type-mismatch] "parameter 'd' expects int, got datetime.datetime"
    run("SELECT id FROM events WHERE day > %(d)s - 7", d=t)
    # error: [param-type-mismatch] "parameter 'd' expects int, got datetime.date"
    run("SELECT id FROM events WHERE day > %(d)s * 7", d=d)
    # error: [param-type-mismatch] "parameter 'd' expects int, got datetime.date"
    run("SELECT id FROM events WHERE id > %(d)s - 7", d=d)
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    run("SELECT id FROM events WHERE day > %(d)s - 7 AND (%(u)s::text = name OR user_id = %(u)s)", d=d, u=i)
    # error: [rejected-query] "PostgreSQL cannot match parameter `x` types INT and TEXT"
    # error: [param-type-mismatch] "parameter 'x' expects int, got datetime.date"
    run("SELECT id FROM events WHERE n = %(x)s OR name = %(x)s", x=d)
```

## A use that may not take the sent type

Only a cast to text, a test for `NULL`, a comparison and the select list are known to take
the sent type, so any other use of the parameter keeps the finding.

```python
from datetime import date, time, timedelta

from db import run

def f(d: date, tm: time, td: timedelta, i: int) -> None:
    # error: [rejected-query] "PostgreSQL cannot match parameter `x` types TEXT and TIMETZ"
    run("SELECT id FROM events WHERE %(x)s::text = name OR tmz = %(x)s", x=td)
    # error: [rejected-query] "PostgreSQL cannot match parameter `x` types TEXT and INTERVAL"
    run("SELECT id FROM events WHERE %(x)s::text = name OR span = %(x)s", x=tm)
    # error: [param-type-mismatch] "parameter 'd' expects int, got datetime.date"
    run("SELECT id FROM events WHERE day > %(d)s - 7; SELECT id FROM events WHERE n = %(d)s", d=d)
    # error: [rejected-query] "PostgreSQL cannot match parameter `x` types DATE and INT"
    run("SELECT id FROM events WHERE %(x)s::date = day OR n = %(x)s", x=i)
    # error: [param-type-mismatch] "parameter 'x' expects str, got int"
    run("SELECT id FROM events WHERE state ? %(x)s", x=i)
    # error: [param-type-mismatch] "parameter 'x' expects str, got int"
    run("SELECT name || %(x)s AS label FROM events", x=i)
    # error: [param-type-mismatch] "parameter 'x' expects int, got datetime.time"
    run("SELECT id FROM events WHERE n > n * %(x)s", x=tm)
    # error: [param-type-mismatch] "parameter 'd' expects int, got datetime.date"
    run("SELECT abs(%(d)s - 7) AS days FROM events", d=d)
    # error: [param-type-mismatch] "parameter 'd' expects int, got datetime.date"
    run("SELECT id FROM events WHERE n = (SELECT %(d)s - 7)", d=d)
    # error: [param-type-mismatch] "parameter 'd' expects int, got datetime.date"
    run("SELECT id FROM events WHERE day > %(d)s - 7 AND n = (%(d)s - 7)::int", d=d)
    # error: [param-type-mismatch] "parameter 'd' expects int, got datetime.date"
    run("INSERT INTO totals (n) SELECT %(d)s - 7", d=d)
    # error: [param-type-mismatch] "parameter 'd' expects int, got datetime.date"
    # error: [select-star]
    run("SELECT *, %(d)s * 7 AS x FROM events", d=d)
```

## A type that is not sent

psycopg sends `None` and a `str` as unknown, so the first use types the parameter: with
`None`, `%(u)s::text IS NULL OR user_id = %(u)s` fails with `operator does not exist: uuid = text`.

```python
from uuid import UUID

from db import run

def f(u: UUID | None, s: str, other) -> None:
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    run("SELECT id FROM events WHERE %(u)s::text IS NULL OR user_id = %(u)s", u=u)
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    run("SELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s", u=s)
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    run("SELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s", u=other)
```

## Driver calls and `--sql` strings

asyncpg sends its parameters untyped, so the query types them.

```python
from datetime import date
from uuid import UUID

import asyncpg
import psycopg

from db import run

async def f(conn: psycopg.Connection, pg: asyncpg.Connection, u: UUID, d: date) -> None:
    conn.execute("SELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s", {"u": u})
    conn.execute("SELECT id FROM events WHERE day > %s - 7", (d,))
    conn.execute("--sql\nSELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s", {"u": u})
    run("--sql\nSELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s", u=u)
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    conn.execute("SELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s", {"u": u, "u": b"x"})
    # error: [rejected-query] "PostgreSQL cannot match parameter 1 types TEXT and UUID"
    await pg.fetch("SELECT id FROM events WHERE $1::text = name OR user_id = $1", u)
    # error: [param-type-mismatch] "parameter 1 expects int, got datetime.date"
    await pg.fetch("SELECT id FROM events WHERE day > $1 - 7", d)
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    q = "--sql\nSELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s"
    run(q, u=u)
```

A line keeps the finding while one of its queries has it.

```python
from uuid import UUID

from db import run

def f(u: UUID, s: str, named: bool) -> None:
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    run("--sql\nSELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s", u=u); run("--sql\nSELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s", u=s)
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and UUID"
    run("--sql\nSELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s" if named else "--sql\nSELECT id FROM events WHERE %(u)s::text = name OR user_id = %(u)s OR length(%(u)s) > 1", u=u)
```

## A query built in branches

Each variant is judged on its own.

```python
from uuid import UUID

from db import run

def f(u: UUID, named: bool) -> None:
    query = "SELECT id FROM events WHERE %(u)s::text = name"
    if named:
        query += " OR user_id = %(u)s"
    # error:
    run(query, u=u)

def g(u: UUID, named: bool) -> None:
    query = "SELECT id FROM events WHERE %(u)s::text = name"
    if named:
        query += " OR n = %(u)s"
    # error: [rejected-query] "PostgreSQL cannot match parameter `u` types TEXT and INT (variant: line 14)"
    run(query, u=u)
```
