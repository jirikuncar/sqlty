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
CREATE TABLE named (rowid STRING NOT NULL);
CREATE TABLE widths (a INT4 NOT NULL, b INT2 NOT NULL, f FLOAT4 NOT NULL, d DECIMAL NOT NULL, x BYTES NOT NULL, day DATE NOT NULL);
CREATE TABLE quoted ("Id" INT PRIMARY KEY, "Value" INT DEFAULT 0);
```

```toml
[tool.sqlty]
dialect = "cockroachdb"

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

A table with a `rowid` column of its own hides a `rowid_1`.

```sql
SELECT *, rowid_1 FROM named
-- columns: rowid: str (TEXT)
-- columns: rowid_1: int (BIGINT)
```

Arithmetic of integers of any width is `BIGINT` and of floats `DOUBLE`. `b'...'` and `x'...'`
are bytes, `B'...'` is a bit string.

```sql
SELECT a + b AS i, a ^ 2 AS p, a << 1 AS s, f * f AS f, day - day AS d, b'a' AS b, x'ff' AS x, B'1' AS bit FROM widths
-- columns: i: int (BIGINT)
-- columns: p: int (BIGINT)
-- columns: s: int (BIGINT)
-- columns: f: float (DOUBLE)
-- columns: d: int (BIGINT)
-- columns: b: bytes (VARBINARY)
-- columns: x: bytes (VARBINARY)
-- columns: bit: str (BIT)
-- rules: i: cockroachdb.arithmetic.integers / cockroachdb.arithmetic.integers
-- rules: p: cockroachdb.arithmetic.integers / cockroachdb.arithmetic.integers
-- rules: s: cockroachdb.arithmetic.shifts / cockroachdb.arithmetic.shifts
-- rules: f: cockroachdb.arithmetic.floats / cockroachdb.arithmetic.floats
-- rules: d: cockroachdb.arithmetic.days / cockroachdb.arithmetic.days
-- rules: b: - / -
-- rules: x: - / -
-- rules: bit: - / -
```

Whole days move a date, and `:::` annotates a type.

```sql
SELECT day + 1 AS a, day - b AS b, 1 + day AS c, a:::INT8 AS d FROM widths
-- columns: a: datetime.date (DATE)
-- columns: b: datetime.date (DATE)
-- columns: c: datetime.date (DATE)
-- columns: d: int (BIGINT)
-- rules: a: cockroachdb.arithmetic.date-days / cockroachdb.arithmetic.date-days
-- rules: b: cockroachdb.arithmetic.date-days / cockroachdb.arithmetic.date-days
-- rules: c: cockroachdb.arithmetic.days-date / cockroachdb.arithmetic.days-date
-- rules: d: - / -
```

`EXTRACT` gives a `float`, where PostgreSQL gives a `Decimal`.

```sql
SELECT EXTRACT(YEAR FROM created) AS y FROM users
-- columns: y: float (DOUBLE)
```

The hidden `rowid` is the primary key, so `ON CONFLICT` may name it.

```python
from sqlty import SQL

a = SQL("--sql\nINSERT INTO named (rowid) VALUES ('a') ON CONFLICT (rowid_1) DO NOTHING")
# error: [rejected-query] "CockroachDB rejects `ON CONFLICT (rowid)`: `named` has no unique index on exactly these columns"
b = SQL("--sql\nINSERT INTO named (rowid) VALUES ('a') ON CONFLICT (rowid) DO NOTHING")
```

CockroachDB takes a row lock in an operand of `UNION`, which PostgreSQL rejects.

```python
from sqlty import SQL

a = SQL("--sql\n(SELECT id FROM users FOR UPDATE) UNION ALL SELECT 1 AS id")
# error:
```

## `CREATE TABLE`

A table reads as `SHOW CREATE TABLE` prints it: indexes and column families are no columns.

`schema.sql`:

```sql
CREATE TABLE public.orders (
	id INT8 NOT NULL,
	customer UUID NULL,
	total DECIMAL(10,2) NOT NULL,
	updated TIMESTAMPTZ NOT NULL ON UPDATE now():::TIMESTAMPTZ,
	label STRING NULL AS (lower('A':::STRING)) STORED,
	secret STRING NOT VISIBLE NULL,
	crdb_internal_id_shard_16 INT8 NOT VISIBLE NOT NULL AS (mod(fnv32(md5(crdb_internal.datums_to_bytes(id))), 16:::INT8)) VIRTUAL,
	CONSTRAINT orders_pkey PRIMARY KEY (id ASC) USING HASH WITH (bucket_count=16),
	CONSTRAINT orders_customer_fkey FOREIGN KEY (customer) REFERENCES public.customers(id) ON UPDATE CASCADE,
	INDEX orders_customer_idx (customer ASC) STORING (total),
	UNIQUE INDEX orders_total_key (total ASC) STORING (label),
	UNIQUE INDEX orders_label_key (label ASC) WHERE total > 1:::DECIMAL,
	INVERTED INDEX orders_secret_idx (secret gin_trgm_ops),
	FAMILY "primary" (id, customer, total),
	FAMILY f2 (updated, label, secret)
) WITH (ttl = 'on', ttl_expire_after = '3 months':::INTERVAL, schema_locked = true);
CREATE TABLE public.notes (
	FAMILY f (body),
	body STRING NULL PRIMARY KEY USING HASH,
	rowid INT8 NOT VISIBLE NOT NULL DEFAULT unique_rowid()
);
CREATE TABLE pages (UNIQUE INDEX (lower(title)), index INT PRIMARY KEY, title STRING);
```

```sql
SELECT * FROM orders
-- columns: id: int (BIGINT)
-- columns: customer: uuid.UUID | None (UUID)
-- columns: total: decimal.Decimal (DECIMAL(10, 2))
-- columns: updated: datetime.datetime (TIMESTAMPTZ)
-- columns: label: str | None (TEXT)

SELECT secret, total ^ 2 AS squared FROM orders
-- columns: secret: str | None (TEXT)
-- columns: squared: decimal.Decimal (DECIMAL)

SELECT *, rowid FROM notes
-- columns: body: str (TEXT)
-- columns: rowid: int (BIGINT)

SELECT index FROM pages
-- columns: index: int (BIGINT)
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

A quoted column is written as it is named.

```sql
UPSERT INTO quoted ("Id", "Value") VALUES ($1, $2) RETURNING "Value"
-- columns: Value: int | None (BIGINT)
-- params: 1: int (BIGINT) NOT NULL
-- params: 2: int (BIGINT) NULL
```

`RETURNING NOTHING` returns no rows.

```python
from sqlty import SQL

a = SQL[None]("--sql\nUPSERT INTO users (id, name) VALUES ($1, $2) RETURNING NOTHING")
b = SQL[None]("--sql\nDELETE FROM users WHERE id = $1 RETURNING NOTHING")
# error: [row-type-without-rows] "SQL[tuple[int]] should be SQL: the statement returns no rows"
c = SQL[tuple[int]]("--sql\nDELETE FROM users WHERE id = $1 RETURNING NOTHING")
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

`IF`, `IFNULL`, `IFERROR` and `ISERROR` are expressions of CockroachDB's own.

```sql
SELECT if(id > 1, name, nick) AS a, ifnull(nick, name) AS b, iferror(id / score, 0) AS c, iserror(id / 0) AS d FROM users
-- columns: a: str | None (TEXT)
-- columns: b: str (TEXT)
-- columns: c: decimal.Decimal | None (DECIMAL)
-- columns: d: bool (BOOLEAN)
-- rules: a: cockroachdb.conditional.branches / cockroachdb.conditional.branches
-- rules: b: cockroachdb.conditional.common / cockroachdb.conditional.common
-- rules: c: cockroachdb.conditional.error / cockroachdb.conditional.error
-- rules: d: cockroachdb.catalog.iserror / cockroachdb.catalog.iserror
```

A placeholder gets a type only where the catalog names one.

```sql
SELECT generate_subscripts($1, $2) AS i
-- params: 1: None (None)
-- params: 2: int (BIGINT)
```

`st_collect` is an aggregate.

```sql
SELECT id, st_collect(NULL::geometry) AS shapes FROM users GROUP BY id
-- columns: id: int (BIGINT)
-- columns: shapes: str | None (GEOMETRY)
-- rules: id: - / -
-- rules: shapes: cockroachdb.aggregates.collect / cockroachdb.aggregates.collect
```

An overload is chosen by the argument types, also where PostgreSQL has one result for all.

```sql
SELECT power(a, b) AS i, power(f, f) AS f, power(d, d) AS d, ln(a) AS l, sign(f) AS s, round(f, 1) AS r, round(d, 1) AS e, left(x, 1) AS x, abs(a) AS n, mod(f, f) AS m, abs(d) AS k, power(a, 0.5) AS w FROM widths
-- columns: i: int (BIGINT)
-- columns: f: float (DOUBLE)
-- columns: d: decimal.Decimal (DECIMAL)
-- columns: l: decimal.Decimal (DECIMAL)
-- columns: s: float (DOUBLE)
-- columns: r: float (DOUBLE)
-- columns: e: decimal.Decimal (DECIMAL)
-- columns: x: bytes (BINARY)
-- columns: n: int (BIGINT)
-- columns: m: float (DOUBLE)
-- columns: k: decimal.Decimal (DECIMAL)
-- columns: w: decimal.Decimal (DECIMAL)
-- rules: i: cockroachdb.math.integers / cockroachdb.math.integers
-- rules: f: cockroachdb.math.floats / cockroachdb.math.floats
-- rules: d: cockroachdb.math.mixed / cockroachdb.math.mixed
-- rules: l: cockroachdb.math.logarithm-integers / cockroachdb.math.logarithm-integers
-- rules: s: cockroachdb.math.floats / cockroachdb.math.floats
-- rules: r: cockroachdb.math.floats / cockroachdb.math.floats
-- rules: e: cockroachdb.math.decimals / cockroachdb.math.decimals
-- rules: x: cockroachdb.strings.ends / cockroachdb.strings.ends
-- rules: n: cockroachdb.math.small-integers / cockroachdb.math.small-integers
-- rules: m: cockroachdb.math.small-floats / cockroachdb.math.small-floats
-- rules: k: cockroachdb.math.exact / cockroachdb.math.exact
-- rules: w: cockroachdb.math.mixed / cockroachdb.math.mixed

SELECT sum(a) AS i, sum(f) AS f, sqrdiff(f) AS q, sqrdiff(a) AS r, bit_and(b) AS b, xor_agg(x) AS x, concat_agg(x) AS c FROM widths
-- columns: i: decimal.Decimal | None (DECIMAL)
-- columns: f: float | None (DOUBLE)
-- columns: q: float | None (DOUBLE)
-- columns: r: decimal.Decimal | None (DECIMAL)
-- columns: b: int | None (BIGINT)
-- columns: x: bytes | None (BINARY)
-- columns: c: bytes | None (BINARY)
-- rules: i: cockroachdb.aggregates.sum-exact / cockroachdb.aggregates.sum-exact
-- rules: f: cockroachdb.aggregates.sum-floats / cockroachdb.aggregates.sum-floats
-- rules: q: cockroachdb.aggregates.squares-floats / cockroachdb.aggregates.squares-floats
-- rules: r: cockroachdb.aggregates.squares / cockroachdb.aggregates.squares
-- rules: b: cockroachdb.aggregates.integers / cockroachdb.aggregates.integers
-- rules: x: cockroachdb.aggregates.strings / cockroachdb.aggregates.strings
-- rules: c: cockroachdb.aggregates.strings / cockroachdb.aggregates.strings

SELECT sum_int(a) AS s, count_rows() AS n FROM widths
-- columns: s: int | None (BIGINT)
-- columns: n: int (BIGINT)

SELECT a:::INT8 AS a FROM widths
-- columns: a: int (BIGINT)

SELECT ntile(2) OVER (ORDER BY a) AS n FROM widths
-- columns: n: int (BIGINT)
-- rules: n: cockroachdb.window.ntile / cockroachdb.window.ntile

SELECT array_cat_agg(ARRAY[1]) AS joined
-- rules: joined: cockroachdb.aggregates.array-cat / cockroachdb.aggregates.array-cat
-- columns: joined: list[int] | None (ARRAY<BIGINT>)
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

## A type named like one only PostgreSQL has

CockroachDB has no range types, so a schema can define `daterange`.

`schema.sql`:

```sql
CREATE TYPE daterange AS (lower DATE, upper DATE);
CREATE TABLE bookings (stay daterange NOT NULL);
```

```sql
SELECT stay FROM bookings
-- inferred: tuple[tuple[datetime.date | None, datetime.date | None]]
```
