# Text arguments PostgreSQL rejects

psycopg sends a `str` as text of unknown type, and PostgreSQL reads it with the input
function of the parameter's type. A `str` literal, or a name bound once to one, is checked
as the server reads it, so text it rejects is reported before the query runs.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TYPE status AS ENUM ('active', 'pending');
CREATE DOMAIN positive AS integer CHECK (VALUE > 0);
CREATE TABLE users (
    id integer PRIMARY KEY,
    small smallint,
    big bigint,
    price numeric(10, 2),
    score real,
    ratio double precision,
    admin boolean,
    ref uuid,
    born date,
    alarm time,
    seen timestamp,
    created_at timestamptz,
    timeout interval,
    status status,
    tier text CHECK (tier IN ('free', 'pro')),
    rank positive
);
```

## Text a type rejects

Each column type reads text its own way. A name bound once to text is checked as its value,
an enum or `CHECK` list judges the text, an explicit cast converts the text in SQL, and a
domain reads it as its base type: its `CHECK` applies to stored values only. Text the server
accepts, such as `"0x1F"`, `"NaN"`, `"yes"` or `"allballs"`, passes.

```python
import psycopg

conn = psycopg.connect("")
# error: [param-type-mismatch] "parameter 1 is 'abc', which is not valid input for integer"
conn.execute("SELECT id FROM users WHERE id = %s", ("abc",))
# error: [param-type-mismatch] "parameter 1 is '70000', which is not valid input for smallint"
conn.execute("SELECT id FROM users WHERE small = %s", ("70000",))
# error: [param-type-mismatch] "parameter 1 is '1.5', which is not valid input for bigint"
conn.execute("SELECT id FROM users WHERE big = %s", ("1.5",))
# error: [param-type-mismatch] "parameter 1 is '1,50', which is not valid input for numeric"
conn.execute("SELECT id FROM users WHERE price = %s", ("1,50",))
# error: [param-type-mismatch] "parameter 1 is 'high', which is not valid input for real"
conn.execute("SELECT id FROM users WHERE score = %s", ("high",))
# error: [param-type-mismatch] "parameter 1 is '1_0.5', which is not valid input for double precision"
conn.execute("SELECT id FROM users WHERE ratio = %s", ("1_0.5",))
# error: [param-type-mismatch] "parameter 1 is '1e39', which is not valid input for real"
conn.execute("SELECT id FROM users WHERE score = %s", ("1e39",))
# error: [param-type-mismatch] "parameter 1 is '1e-400', which is not valid input for double precision"
conn.execute("SELECT id FROM users WHERE ratio = %s", ("1e-400",))
# error: [param-type-mismatch] "parameter 1 is '1e-20000', which is not valid input for numeric"
conn.execute("SELECT id FROM users WHERE price = %s", ("1e-20000",))
# error: [param-type-mismatch] "parameter 1 is 'o', which is not valid input for boolean"
conn.execute("SELECT id FROM users WHERE admin = %s", ("o",))
# error: [param-type-mismatch] "parameter 1 is 'a0eebc99', which is not valid input for uuid"
conn.execute("SELECT id FROM users WHERE ref = %s", ("a0eebc99",))
# error: [param-type-mismatch] "parameter 1 is '2026-02-30', which is not valid input for date"
conn.execute("SELECT id FROM users WHERE born = %s", ("2026-02-30",))
# error: [param-type-mismatch] "parameter 1 is '25:00', which is not valid input for time"
conn.execute("SELECT id FROM users WHERE alarm = %s", ("25:00",))
# error: [param-type-mismatch] "parameter 1 is '2026-11-26 25:00', which is not valid input for timestamp"
conn.execute("SELECT id FROM users WHERE seen = %s", ("2026-11-26 25:00",))
# error: [param-type-mismatch] "parameter 1 is 'not a date', which is not valid input for timestamp with time zone"
conn.execute("SELECT id FROM users WHERE created_at > %s", ("not a date",))
# error: [param-type-mismatch] "parameter 1 is 'forever', which is not valid input for interval"
conn.execute("SELECT id FROM users WHERE timeout = %s", ("forever",))
conn.execute("SELECT id FROM users WHERE id = %s AND small = %s AND big = %s", ("1", " 42 ", "0x1F"))
conn.execute("SELECT id FROM users WHERE price = %s AND score = %s AND ratio = %s", ("1_000.50", "NaN", "-Infinity"))
conn.execute("SELECT id FROM users WHERE admin = %s AND ref = %s", ("yes", "{A0EEBC99-9C0B4EF8-BB6D6BB9-BD380A11}"))
conn.execute("SELECT id FROM users WHERE born = %s AND alarm = %s AND seen = %s", ("2026-11-26", "allballs", "yesterday"))
conn.execute("SELECT id FROM users WHERE created_at > %s AND born < %s", ("infinity", "January 8, 99 BC"))
conn.execute("SELECT id FROM users WHERE timeout = %s AND seen = %s", ("1 day 2 hours ago", "2026-11-26T07:00:00.5"))
# error: [param-type-mismatch] "parameter 1 is 'deleted', not one of 'active', 'pending'"
conn.execute("SELECT id FROM users WHERE status = %s", ("deleted",))
# error: [param-type-mismatch] "parameter 'tier' is 'Pro', not one of 'free', 'pro'"
conn.execute("SELECT id FROM users WHERE tier = %(tier)s", {"tier": "Pro"})
conn.execute("SELECT id FROM users WHERE status = %s AND tier = %s", ("active", "pro"))
conn.execute("SELECT id FROM users WHERE id::text = %s::text", ("abc",))
conn.execute("SELECT id FROM users WHERE rank = %s", ("-1",))
# error: [param-type-mismatch] "parameter 1 is 'one', which is not valid input for integer"
conn.execute("SELECT id FROM users WHERE rank = %s", ("one",))
ID = "abc"
OTHER = "1"
OTHER = "x"

def find(conn: psycopg.Connection, given: str = "abc") -> None:
    local = "2026-13-01"
    # error: [param-type-mismatch] "parameter 1 is 'abc', which is not valid input for integer"
    conn.execute("SELECT id FROM users WHERE id = %s", (ID,))
    # error: [param-type-mismatch] "parameter 1 is '2026-13-01', which is not valid input for date"
    conn.execute("SELECT id FROM users WHERE born = %s", (local,))
    conn.execute("SELECT id FROM users WHERE id = %s", (OTHER,))
    conn.execute("SELECT id FROM users WHERE id = %s", (given,))

def reassigned(conn: psycopg.Connection, value: str) -> None:
    value = "abc"
    conn.execute("SELECT id FROM users WHERE id = %s", (value,))

def twice(conn: psycopg.Connection, flag: bool) -> None:
    value = "abc"
    if flag:
        value += "1"
    conn.execute("SELECT id FROM users WHERE id = %s", (value,))
```

## JSON and array text

A `json` or `jsonb` parameter takes a JSON document, without the `NaN` and `Infinity` that
Python's `json.dumps` writes. An array parameter takes an array literal in braces, after
optional subscript ranges, not JSON's brackets. A parameter with a cast is not judged, and the
items of an array literal are not read.

`schema.sql`:

```sql
CREATE TABLE docs (body jsonb, raw json, ids int[], tags text[]);
```

```python
import psycopg

conn = psycopg.connect("")
# error: [param-type-mismatch] "parameter 1 is '{not json', which is not valid JSON"
conn.execute("INSERT INTO docs (body) VALUES (%s)", ("{not json",))
# error: [param-type-mismatch] "parameter 1 is '', which is not valid JSON"
conn.execute("INSERT INTO docs (raw) VALUES (%s)", ("",))
# error: [param-type-mismatch] "parameter 'body' is '{"a": NaN}', which is not valid JSON"
conn.execute("INSERT INTO docs (body) VALUES (%(body)s)", {"body": '{"a": NaN}'})
# error: [param-type-mismatch] "parameter 1 is '[1,2]', which is no array literal"
conn.execute("INSERT INTO docs (ids) VALUES (%s)", ("[1,2]",))
# error: [param-type-mismatch] "parameter 1 is 'a,b', which is no array literal"
conn.execute("INSERT INTO docs (tags) VALUES (%s)", ("a,b",))
# error: [param-type-mismatch] "parameter 1 is '', which is no array literal"
conn.execute("INSERT INTO docs (tags) VALUES (%s)", ("",))
conn.execute("INSERT INTO docs (body, raw) VALUES (%s, %s)", ('{"a": [1, null]}', ' "text" '))
conn.execute("INSERT INTO docs (ids, tags) VALUES (%s, %s)", ("{1,2}", " {}"))
conn.execute("INSERT INTO docs (ids) VALUES (%s)", ("[0:1]={1,2}",))
conn.execute("INSERT INTO docs (ids) VALUES (%s)", ("[0:1] = {1,2}",))
conn.execute("INSERT INTO docs (body) VALUES (to_jsonb(%s::text))", ("{not json",))

def patch(conn: psycopg.Connection, body: str) -> None:
    draft = "{'a': 1}"
    # error: [param-type-mismatch] "parameter 1 is "{'a': 1}", which is not valid JSON"
    conn.execute("INSERT INTO docs (body) VALUES (%s)", (draft,))
    conn.execute("INSERT INTO docs (body) VALUES (%s)", (body,))
```

## JSON text for asyncpg

An asyncpg connection encodes a `str` with the JSON codec `set_type_codec` gave it, so the
text is a value and not the document the server reads.

`schema.sql`:

```sql
CREATE TABLE docs (body jsonb, raw json, ref uuid);
```

```python
import json
import asyncpg
from sqlty import SQL
from sqlty.drivers.asyncpg import execute

async def save(conn: asyncpg.Connection) -> None:
    await conn.set_type_codec("jsonb", encoder=json.dumps, decoder=json.loads, schema="pg_catalog")
    await conn.execute("INSERT INTO docs (body) VALUES ($1)", "hello")
    await conn.execute("INSERT INTO docs (raw) VALUES ($1)", "hello")
    await execute(conn, SQL("INSERT INTO docs (body) VALUES ($1)"), "hello")
    # error: [param-type-mismatch] "parameter 1 is 'hello', which is not valid input for uuid"
    await conn.execute("INSERT INTO docs (ref) VALUES ($1)", "hello")
```

## MySQL and SQLite are not judged

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id integer PRIMARY KEY, born date);
```

```python
import psycopg

conn = psycopg.connect("")
conn.execute("SELECT id FROM users WHERE id = %s AND born = %s", ("abc", "not a date"))
# error:
```
