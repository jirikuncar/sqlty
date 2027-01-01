# PostgreSQL query parameters

A placeholder has no type of its own: it takes one from its context. `%s`,
`%(name)s` (psycopg) and `$1` (asyncpg) are read alike.

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    age INTEGER,
    born DATE,
    tags TEXT[],
    uid UUID NOT NULL
);

CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL,
    total NUMERIC(10, 2) NOT NULL
);
```

## Comparison

The other side of the comparison types the parameter.

```sql
SELECT id FROM users WHERE name = %s AND age > %s AND born <= %s
-- params: 1: str (TEXT)
-- params: 2: int (INT)
-- params: 3: datetime.date (DATE)

-- A parameter on the left side:
SELECT id FROM users WHERE %s < age
-- params: 1: int (INT)

-- Native numbering:
SELECT id FROM users WHERE name = $2 AND id = $1
-- params: 1: int (INT)
-- params: 2: str (TEXT)

-- Named parameters share one entry:
SELECT id FROM users WHERE id = %(id)s OR age > %(id)s OR name = %(name)s
-- params: id: int (INT)
-- params: name: str (TEXT)
```

### `:name`, as SQLAlchemy's `text()` writes it

`::` casts, array slices and a `:name` followed by `::` are not placeholders.

```sql
SELECT tags[1:2], age::text, :id::int AS id FROM users WHERE id = :id AND name = :name AND born > '2024-01-01 10:30'
-- params: id: int (INT)
-- params: name: str (TEXT)

INSERT INTO users (id, name, uid) VALUES (:id, :name, :uid)
-- params: id: int (INT) NOT NULL
-- params: name: str (TEXT) NOT NULL
-- params: uid: uuid.UUID (UUID) NOT NULL

-- Qualified columns, joins and subqueries:
SELECT u.id
FROM users u JOIN orders o ON o.user_id = u.id AND o.total > %s
WHERE u.name = %s
  AND EXISTS (SELECT 1 FROM orders x WHERE x.user_id = u.id AND u.age > %s)
-- params: 1: decimal.Decimal (DECIMAL(10, 2))
-- params: 2: str (TEXT)
-- params: 3: int (INT)

-- Common table expressions and derived tables:
WITH t AS (SELECT id AS k FROM users WHERE name = %s)
SELECT k FROM t WHERE k = %s AND k IN (SELECT a FROM (SELECT age AS a FROM users WHERE id = %s) s)
-- params: 1: str (TEXT)
-- params: 2: int (INT)
-- params: 3: int (INT)
```

`IN :name` is a list parameter, as SQLAlchemy expands it, typed like `= ANY(:name)`:

```sql
SELECT id FROM users WHERE id IN :ids AND name NOT IN :names
-- params: ids: list[int] (ARRAY<INT>)
-- params: names: list[str] (ARRAY<TEXT>)

SELECT id FROM users WHERE id IN (:id, 1) AND id IN (SELECT user_id FROM orders WHERE total > :total)
-- params: id: int (INT)
-- params: total: decimal.Decimal (DECIMAL(10, 2))
```

The `IN` of `position(substring IN string)` takes one value, not a list:

```sql
SELECT id FROM users WHERE position('a' IN :text) > 0 AND id IN :ids
-- params: text: str (TEXT)
-- params: ids: list[int] (ARRAY<INT>)
```

## BETWEEN, IN, LIKE and ANY

```sql
SELECT id FROM users
WHERE id BETWEEN %s AND %s AND name IN (%s, 'a') AND name LIKE %s
  AND id IN (SELECT user_id FROM orders WHERE total > %s)
-- params: 1: int (INT)
-- params: 2: int (INT)
-- params: 3: str (TEXT)
-- params: 4: str (TEXT)
-- params: 5: decimal.Decimal (DECIMAL(10, 2))

-- ANY(%s) is an array
SELECT id FROM users WHERE id = ANY(%s) AND name = ANY($2)
-- params: 1: list[int] (ARRAY<INT>)
-- params: 2: list[str] (ARRAY<TEXT>)

-- Searching an array column:
SELECT id FROM users WHERE %s = ANY(tags)
-- params: 1: str (TEXT)

-- Elements of an `ARRAY`:
SELECT id FROM users WHERE id = ALL(ARRAY[%s, %s])
-- params: 1: int (INT)
-- params: 2: int (INT)

-- `LIKE ANY ($1)` and `LIKE ALL ($1)` match against an array of patterns.
SELECT id FROM users WHERE name LIKE ANY (%s) AND name ILIKE ALL ($2) AND name NOT LIKE ANY (ARRAY[$3, 'x'])
-- params: 1: list[str] (ARRAY<TEXT>)
-- params: 2: list[str] (ARRAY<TEXT>)
-- params: 3: str (TEXT)

-- A pattern array built by a function is not a parameter.
SELECT id FROM users WHERE name LIKE ANY (string_to_array(%s, ','))
-- params: 1: None (None)

-- SIMILAR TO
SELECT id FROM users WHERE name SIMILAR TO %s
-- params: 1: str (TEXT)
```

## INSERT takes the target column

A `NOT NULL` column makes the parameter non-null; a nullable column admits `None`.

```sql
INSERT INTO users (id, name, age) VALUES (%s, %s, %s)
-- params: 1: int (INT) NOT NULL
-- params: 2: str (TEXT) NOT NULL
-- params: 3: int (INT) NULL

-- Without a column list:
INSERT INTO orders VALUES (%s, %s, %s), (%s, %s, %s)
-- params: 1: int (INT) NOT NULL
-- params: 2: int (INT) NOT NULL
-- params: 3: decimal.Decimal (DECIMAL(10, 2)) NOT NULL
-- params: 4: int (INT) NOT NULL
-- params: 5: int (INT) NOT NULL
-- params: 6: decimal.Decimal (DECIMAL(10, 2)) NOT NULL
```

`ON CONFLICT DO UPDATE`:

```sql
INSERT INTO users (id, name) VALUES (%s, %s)
ON CONFLICT (id) DO UPDATE SET name = %s, age = %s
-- params: 1: int (INT) NOT NULL
-- params: 2: str (TEXT) NOT NULL
-- params: 3: str (TEXT) NOT NULL
-- params: 4: int (INT) NULL
```

Every row of a `UNION` is stored, so both sides take the target columns. Only the left
side of `EXCEPT` and `INTERSECT` is.

```sql
INSERT INTO users (name, age) SELECT %s, %s UNION ALL SELECT %s, %s
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL
-- params: 3: str (TEXT) NOT NULL
-- params: 4: int (INT) NULL

INSERT INTO users (name, age) SELECT %s, %s EXCEPT SELECT %s, %s
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL
-- params: 3: None (None)
-- params: 4: None (None)

-- `UNION BY NAME` matches the sides by name, not position:
INSERT INTO users (name, age) SELECT %s AS name, %s AS age UNION BY NAME SELECT %s AS age, %s AS name
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL
-- params: 3: None (None)
-- params: 4: None (None)

-- In a row, the values are typed one after another, each by its column and then by its
-- expression:
INSERT INTO users (id, name) VALUES ($1 + 1, $1)
-- params: 1: int (INT) NOT NULL

-- A parenthesized query or one with a `WITH` clause is stored as well:
INSERT INTO users (name, age) (SELECT %s, %s)
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL

INSERT INTO users (name, age) WITH n AS (SELECT 1) VALUES (%s, %s)
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL

INSERT INTO users (name, age) (VALUES (%s, %s))
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL

-- `TABLE` stores rows without placeholders:
INSERT INTO users (name) SELECT %s UNION TABLE users
-- params: 1: str (TEXT) NOT NULL
```

## UPDATE, DELETE, casts and LIMIT

```sql
UPDATE users SET name = %s, age = %s WHERE id = %s
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL
-- params: 3: int (INT)

DELETE FROM orders WHERE user_id = %s AND total > %s
-- params: 1: int (INT)
-- params: 2: decimal.Decimal (DECIMAL(10, 2))

-- `SET (a, b) = (...)` stores each value in its column, by position, from a row or a
-- subquery.
UPDATE users SET (name, age) = (%s, %s) WHERE id = %s
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL
-- params: 3: int (INT)

UPDATE users SET (name, age) = (SELECT %s, %s) WHERE id = %s
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL
-- params: 3: int (INT)

UPDATE users SET (age) = ROW(%s), (name, born) = ROW(%s, %s)
-- params: 1: int (INT) NULL
-- params: 2: str (TEXT) NOT NULL
-- params: 3: datetime.date (DATE) NULL

-- A column the schema doesn't have types nothing:
UPDATE users SET (nope, age) = (SELECT %s, %s)
-- params: 1: None (None)
-- params: 2: int (INT) NULL

-- A parameter before the last argument of `COALESCE` may be NULL: a later argument stands
-- in for it. The last one is not.
UPDATE users SET name = COALESCE(%s, name), age = COALESCE(age, %s) WHERE id = %s
-- params: 1: str (TEXT) NULL
-- params: 2: int (INT)
-- params: 3: int (INT)

-- Explicit casts
SELECT %s::int, CAST(%s AS date), %s::text[], %s::uuid
-- params: 1: int (INT)
-- params: 2: datetime.date (DATE)
-- params: 3: list[str] (ARRAY<TEXT>)
-- params: 4: uuid.UUID (UUID)

-- LIMIT and OFFSET
SELECT id FROM users LIMIT %s OFFSET %s
-- params: 1: int (BIGINT)
-- params: 2: int (BIGINT)
```

## Conditions

A parameter that is a condition on its own is a boolean: PostgreSQL types `WHERE $1` as
`boolean`, and rejects an integer there (`argument of WHERE must be type boolean`).

```sql
SELECT id, CASE WHEN $1 THEN name ELSE 'x' END AS display FROM users
-- params: 1: bool (BOOLEAN)

SELECT id FROM users WHERE $1 AND age > $2 OR NOT ($3)
-- params: 1: bool (BOOLEAN)
-- params: 2: int (INT)
-- params: 3: bool (BOOLEAN)

SELECT count(*) FILTER (WHERE %s) FROM users GROUP BY age HAVING %s
-- params: 1: bool (BOOLEAN)
-- params: 2: bool (BOOLEAN)

SELECT 1 FROM users u JOIN orders o ON %s
-- params: 1: bool (BOOLEAN)

UPDATE users SET age = 1 WHERE %s
-- params: 1: bool (BOOLEAN)

DELETE FROM orders WHERE %s
-- params: 1: bool (BOOLEAN)

INSERT INTO users (id, name, uid) VALUES (1, 'a', gen_random_uuid())
ON CONFLICT (id) DO UPDATE SET age = 1 WHERE %s
-- params: 1: bool (BOOLEAN)

-- A simple `CASE` compares its operand with its `WHEN` values instead:
SELECT CASE age WHEN %s THEN 'one' END FROM users
-- params: 1: int (INT)
```

## Function arguments

Known signatures type their arguments; `COALESCE` and friends share one type.

```sql
SELECT lpad(name, %s, %s), coalesce(age, %s) FROM users WHERE lower(name) = lower(%s)
-- params: 1: int (INT)
-- params: 2: str (TEXT)
-- params: 3: int (INT)
-- params: 4: str (TEXT)

-- `SUBSTRING` bounds and server functions:
SELECT substr(name, %s), substring(name FROM %s FOR %s), pg_notify(%s, %s), pg_advisory_lock(%s) FROM users
-- params: 1: int (INT)
-- params: 2: int (INT)
-- params: 3: int (INT)
-- params: 4: str (TEXT)
-- params: 5: str (TEXT)
-- params: 6: int (BIGINT)
```

### Functions in the schema

A function the schema declares types its arguments, when the overloads a call
fits agree on them. A `VARIADIC` argument stays untyped.

`schema.sql`:

```sql
CREATE FUNCTION finish_job(job_id BIGINT, new_status TEXT) RETURNS VOID LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION tag(id INTEGER, VARIADIC names TEXT[]) RETURNS INTEGER LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION pick(a INTEGER) RETURNS INTEGER LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION pick(a TEXT) RETURNS INTEGER LANGUAGE sql AS 'SELECT 1';
```

```sql
SELECT finish_job(%(job_id)s, %(status)s), tag(%(id)s, %(name)s), pick(%(a)s)
-- params: job_id: int (BIGINT)
-- params: status: str (TEXT)
-- params: id: int (INT)
-- params: name: None (None)
-- params: a: None (None)
```

## Operators type the other operand

An arithmetic, array, `jsonb` or network operator types a parameter the way
PostgreSQL resolves it: a number like the other number, an interval next to a
timestamp, an array like the other array, a `jsonb` key as text.

`schema.sql`:

```sql
CREATE TABLE events (
    id INTEGER PRIMARY KEY,
    n INTEGER NOT NULL,
    total NUMERIC(10, 2) NOT NULL,
    at TIMESTAMP NOT NULL,
    span INTERVAL NOT NULL,
    note TEXT NOT NULL,
    ids INTEGER[] NOT NULL,
    doc JSONB NOT NULL,
    ip INET NOT NULL
);
```

```sql
SELECT id FROM events WHERE n + %s > 10 AND total * %s > 1 AND at + %s < now() AND span * %s > span
-- params: 1: int (INT)
-- params: 2: decimal.Decimal (DECIMAL(10, 2))
-- params: 3: datetime.timedelta (INTERVAL)
-- params: 4: float (DOUBLE)

SELECT id FROM events WHERE ids @> %s AND doc @> %s AND doc ? %s AND doc ->> %s = %s AND ip << %s AND note = %s || 'x'
-- params: 1: list[int] (ARRAY<INT>)
-- params: 2: typing.Any (JSONB)
-- params: 3: str (TEXT)
-- params: 4: str (TEXT)
-- params: 5: str (TEXT)
-- params: 6: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface (INET)
-- params: 7: str (TEXT)

SELECT id FROM events WHERE ip && %s AND %s <<= ip AND ids && %s AND %s / 2 > n AND span / %s > span - %s AND %s || ids = ids
-- params: 1: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface (INET)
-- params: 2: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface (INET)
-- params: 3: list[int] (ARRAY<INT>)
-- params: 4: int (INT)
-- params: 5: float (DOUBLE)
-- params: 6: datetime.timedelta (INTERVAL)
-- params: 7: list[int] (ARRAY<INT>)
```

`%s - INTERVAL '1 day'` alone could be an interval or a timestamp minus one, and
PostgreSQL reads it as an interval. Compared with a timestamp or a date, the parameter
is what that side is for a driver that sends parameter types, as psycopg does. asyncpg
sends them untyped, so PostgreSQL rejects the comparison; `sqlty check` reports it.

```sql
SELECT id FROM events WHERE at < %s - INTERVAL '3 months' AND (INTERVAL '1 day' + %s) >= at AND span > %s - INTERVAL '1 day'
-- params: 1: datetime.datetime (TIMESTAMP)
-- params: 2: datetime.datetime (TIMESTAMP)
-- params: 3: datetime.timedelta (INTERVAL)

-- Alone, it has no type sqlty can hold the value to: psycopg may pass a date, a time or a
-- `timedelta`. Stored in a column, it is what the column is.
INSERT INTO events (id, n, at, span, note, ids, doc, ip) SELECT n, n, %s + n * INTERVAL '1 second', %s - INTERVAL '1 day', '', '{}', '{}', '::1' FROM generate_series(1, 3) n RETURNING %s + INTERVAL '1 day'
-- params: 1: datetime.datetime (TIMESTAMP)
-- params: 2: datetime.timedelta (INTERVAL)
-- params: 3: None (None)

-- Rows, `CASE` and `AT TIME ZONE`:
SELECT CASE WHEN n > %s THEN %s ELSE note END, at AT TIME ZONE %s FROM events WHERE (id, note) = (%s, %s)
-- params: 1: int (INT)
-- params: 2: str (TEXT)
-- params: 3: str (TEXT)
-- params: 4: int (INT)
-- params: 5: str (TEXT)

-- `INSERT ... SELECT` and functions in `FROM`:
INSERT INTO events (id, n, note) SELECT %s, %s, %s
-- params: 1: int (INT) NOT NULL
-- params: 2: int (INT) NOT NULL
-- params: 3: str (TEXT) NOT NULL

SELECT g FROM generate_series(1, %s) AS g
-- params: 1: int (INT)
```

## Edge cases

```sql
SELECT %s, id FROM nosuch WHERE x = %s
-- params: 1: None (None)
-- params: 2: None (None)

-- No parameters
SELECT id FROM users
-- params:

-- Unparseable queries have no parameters
SELEC id FROM users WHERE id = %s
-- params: None

-- E strings take backslash escapes
SELECT E'it\'s ?', id FROM users WHERE name = %s
-- params: 1: str (TEXT)

-- An explicit cast marks the parameter
SELECT %s::text
-- params: 1: str (TEXT)
```

## Arguments typed by rules

The rule of a function types its placeholders by position.

```sql
SELECT lower(%s) AS a, left(%s, %s) AS b, to_char(born, %s) AS c FROM users
-- params: 1: str (TEXT)
-- params: 2: str (TEXT)
-- params: 3: int (INT)
-- params: 4: str (TEXT)

SELECT trim(both %s from name) AS a, btrim('\x00'::bytea, %s) AS b FROM users
-- params: 1: str (TEXT)
-- params: 2: bytes (BYTEA)

SELECT coalesce(age, %s) AS a, nullif(%s, name) AS b, greatest(born, %s, %s) AS c FROM users
-- params: 1: int (INT)
-- params: 2: str (TEXT)
-- params: 3: datetime.date (DATE)
-- params: 4: datetime.date (DATE)

SELECT coalesce(%s, %s) AS a
-- params: 1: None (None) NULL
-- params: 2: None (None)

SELECT id FROM generate_series(%s, age) AS id, users
-- params: 1: int (INT)

SELECT ceil(%s) AS a, power(%s, 1.5) AS b, power(%s, 2) AS c
-- params: 1: float (DOUBLE)
-- params: 2: decimal.Decimal (DECIMAL)
-- params: 3: float (DOUBLE)
```

## Syntax

`AT TIME ZONE`, `LIKE`, `OVERLAY` and the like type their placeholders as the function each
stands for; next to a `bytea` the other side is one.

```sql
SELECT born::timestamp AT TIME ZONE %s AS a, timezone(%s, born::timestamp) AS b FROM users
-- params: 1: str (TEXT)
-- params: 2: str (TEXT)

SELECT overlay(name placing %s from %s for %s) AS a, position(%s in name) AS b FROM users
-- params: 1: str (TEXT)
-- params: 2: int (INT)
-- params: 3: int (INT)
-- params: 4: str (TEXT)

SELECT id FROM users WHERE name LIKE %s AND '\x00'::bytea LIKE %s AND name SIMILAR TO %s
-- params: 1: str (TEXT)
-- params: 2: bytes (BYTEA)
-- params: 3: str (TEXT)

SELECT trim(both %s from '\x00'::bytea) AS a, %s IS JSON AS b
-- params: 1: bytes (BYTEA)
-- params: 2: str (TEXT)
```
