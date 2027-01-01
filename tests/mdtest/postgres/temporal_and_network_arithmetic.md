# Date, time, interval and address arithmetic

PostgreSQL's date/time operators (Table 9.32) and address operators (Table
9.39), from the rules in `rules/postgres/arithmetic.inference.toml`. A result
is NULL when an operand is.

`schema.sql`:

```sql
CREATE TABLE t (
    d DATE NOT NULL,
    t TIME NOT NULL,
    tz TIMETZ NOT NULL,
    ts TIMESTAMP NOT NULL,
    tstz TIMESTAMPTZ NOT NULL,
    iv INTERVAL NOT NULL,
    n INTEGER NOT NULL,
    f DOUBLE PRECISION NOT NULL,
    s SMALLINT NOT NULL,
    x NUMERIC(10, 2) NOT NULL,
    a INET NOT NULL,
    c CIDR NOT NULL,
    maybe_d DATE,
    maybe_iv INTERVAL
);
```

## Dates, times and intervals

```sql
-- A date becomes a timestamp; timestamps and times keep their type.
SELECT d + iv AS a, d - iv AS b, iv + d AS c, ts + iv AS e, tstz - iv AS f, iv + tstz AS g, t + iv AS h, tz - iv AS i, iv + t AS j, iv + ts AS k, tstz + iv AS l, tz + iv AS m, t - iv AS o, ts - iv AS p FROM t
-- columns: a: datetime.datetime (TIMESTAMP)
-- columns: b: datetime.datetime (TIMESTAMP)
-- columns: c: datetime.datetime (TIMESTAMP)
-- columns: e: datetime.datetime (TIMESTAMP)
-- columns: f: datetime.datetime (TIMESTAMPTZ)
-- columns: g: datetime.datetime (TIMESTAMPTZ)
-- columns: h: datetime.time (TIME)
-- columns: i: datetime.time (TIMETZ)
-- columns: j: datetime.time (TIME)
-- columns: k: datetime.datetime (TIMESTAMP)
-- columns: l: datetime.datetime (TIMESTAMPTZ)
-- columns: m: datetime.time (TIMETZ)
-- columns: o: datetime.time (TIME)
-- columns: p: datetime.datetime (TIMESTAMP)

-- Days, dates and times
SELECT d + n AS a, d - s AS b, n + d AS c, d - d AS e, d + t AS f, t + d AS g, d + tz AS h, tz + d AS i, d - n AS j FROM t
-- columns: a: datetime.date (DATE)
-- columns: b: datetime.date (DATE)
-- columns: c: datetime.date (DATE)
-- columns: e: int (INT)
-- columns: f: datetime.datetime (TIMESTAMP)
-- columns: g: datetime.datetime (TIMESTAMP)
-- columns: h: datetime.datetime (TIMESTAMPTZ)
-- columns: i: datetime.datetime (TIMESTAMPTZ)
-- columns: j: datetime.date (DATE)

-- Differences
SELECT t - t AS a, ts - ts AS b, tstz - tstz AS c FROM t
-- columns: a: datetime.timedelta (INTERVAL)
-- columns: b: datetime.timedelta (INTERVAL)
-- columns: c: datetime.timedelta (INTERVAL)

-- Timestamps and dates
-- A date next to a timestamp converts to one, so their difference is an interval.
SELECT ts - d AS a, d - ts AS b, tstz - d AS c, d - tstz AS e, now() - d AS f FROM t
-- columns: a: datetime.timedelta (INTERVAL)
-- columns: b: datetime.timedelta (INTERVAL)
-- columns: c: datetime.timedelta (INTERVAL)
-- columns: e: datetime.timedelta (INTERVAL)
-- columns: f: datetime.timedelta (INTERVAL)
```

## Intervals, nullability and addresses

```sql
SELECT iv + iv AS a, iv - iv AS b, iv * n AS c, x * iv AS e, iv / x AS f, -iv AS g, iv * f AS h, f * iv AS i, iv / f AS j FROM t
-- columns: a: datetime.timedelta (INTERVAL)
-- columns: b: datetime.timedelta (INTERVAL)
-- columns: c: datetime.timedelta (INTERVAL)
-- columns: e: datetime.timedelta (INTERVAL)
-- columns: f: datetime.timedelta (INTERVAL)
-- columns: g: datetime.timedelta (INTERVAL)
-- columns: h: datetime.timedelta (INTERVAL)
-- columns: i: datetime.timedelta (INTERVAL)
-- columns: j: datetime.timedelta (INTERVAL)

-- Nullable operands
SELECT maybe_d + 1 AS a, d + maybe_iv AS b, maybe_iv / 2 AS c FROM t
-- columns: a: datetime.date | None (DATE)
-- columns: b: datetime.datetime | None (TIMESTAMP)
-- columns: c: datetime.timedelta | None (INTERVAL)

-- Addresses
SELECT a - c AS a, a + n AS b, c - n AS c, n + a AS e FROM t
-- columns: a: int (BIGINT)
-- columns: b: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface (INET)
-- columns: c: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface (INET)
-- columns: e: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface (INET)

-- Exponentiation
-- `numeric ^ numeric` covers an integer next to a numeric; anything else is
-- `double precision`.
SELECT x ^ n AS a, n ^ x AS b, x ^ x AS c, n ^ n AS e FROM t
-- columns: a: decimal.Decimal (DECIMAL)
-- columns: b: decimal.Decimal (DECIMAL)
-- columns: c: decimal.Decimal (DECIMAL)
-- columns: e: float (DOUBLE)
```

## A time of day is read as an interval

PostgreSQL has no minus, sum or average of a `time`, and adds one to a timestamp as an interval.

`schema.sql`:

```sql
CREATE TABLE t (tm TIME NOT NULL, tz TIMETZ NOT NULL, iv INTERVAL NOT NULL, d DATE NOT NULL, ts TIMESTAMP NOT NULL, tt TIMESTAMPTZ NOT NULL);
```

```sql
SELECT -tm AS a, sum(tm) AS b, avg(tm) AS c FROM t
-- columns: a: datetime.timedelta (INTERVAL)
-- columns: b: datetime.timedelta | None (INTERVAL)
-- columns: c: datetime.timedelta | None (INTERVAL)
-- rules: a: postgres.datetime.negated-time / postgres.datetime.negated-time
-- rules: b: postgres.aggregate.times / postgres.aggregate.times
-- rules: c: postgres.aggregate.times / postgres.aggregate.times

SELECT ts + tm AS a, tm + tt AS b, tz - tm AS c, d - tm AS d, iv - tm AS e, ts - tt AS f, tt - ts AS g FROM t
-- columns: a: datetime.datetime (TIMESTAMP)
-- columns: b: datetime.datetime (TIMESTAMPTZ)
-- columns: c: datetime.time (TIMETZ)
-- columns: d: datetime.datetime (TIMESTAMP)
-- columns: e: datetime.timedelta (INTERVAL)
-- columns: f: datetime.timedelta (INTERVAL)
-- columns: g: datetime.timedelta (INTERVAL)
```

## A literal takes the type of the other operand

PostgreSQL first reads a string literal as the type beside it, when an operator takes that type
twice: `ts - '2024-01-01'` is an interval and `jb || '{}'` is `jsonb`. A `text` value beside
`jsonb` makes `||` concatenate text.

`schema.sql`:

```sql
CREATE TABLE t (i INT NOT NULL, tx TEXT NOT NULL, jb JSONB NOT NULL, ba BYTEA NOT NULL, d DATE NOT NULL, ts TIMESTAMP NOT NULL, ia INT[] NOT NULL);
```

```sql
SELECT jb || '{}' AS a, '{}' || jb AS b, jb || tx AS c, tx || jb AS d, ba || 'x' AS e, ts - '2024-01-01' AS f, d - '2024-01-01' AS g, i * '2' AS h, i || 'x' AS i, ia || '{1}' AS j FROM t
-- columns: a: typing.Any (JSONB)
-- columns: b: typing.Any (JSONB)
-- columns: c: str (TEXT)
-- columns: d: str (TEXT)
-- columns: e: bytes (VARBINARY)
-- columns: f: datetime.timedelta (INTERVAL)
-- columns: g: int (INT)
-- columns: h: int (INT)
-- columns: i: str (TEXT)
-- columns: j: list[int] (ARRAY<INT>)
```

## NULL and a placeholder take the type of the other operand

When no operator takes the type beside it twice, PostgreSQL prefers text for `||`, an interval
added to a timestamp and a number that scales an interval.

`schema.sql`:

```sql
CREATE TABLE t (i INT NOT NULL, bi BIGINT NOT NULL, n NUMERIC NOT NULL, tm TIME NOT NULL, tz TIMETZ NOT NULL, iv INTERVAL NOT NULL, d DATE NOT NULL, ts TIMESTAMP NOT NULL, jb JSONB NOT NULL, ba BYTEA NOT NULL, ia INT[] NOT NULL);
```

```sql
SELECT i || NULL AS a, NULL || ba AS b, ts + '1 day' AS c, NULL + tm AS d, tz - '1 day' AS e, iv * '2' AS f, iv / NULL AS g, tm * 2 AS h, n ^ NULL AS i, bi << NULL AS j, d + NULL AS k FROM t
-- columns: a: str | None (TEXT)
-- columns: b: bytes | None (VARBINARY)
-- columns: c: datetime.datetime (TIMESTAMP)
-- columns: d: datetime.time | None (TIME)
-- columns: e: datetime.time (TIMETZ)
-- columns: f: datetime.timedelta (INTERVAL)
-- columns: g: datetime.timedelta | None (INTERVAL)
-- columns: h: datetime.timedelta (INTERVAL)
-- columns: i: decimal.Decimal | None (DECIMAL)
-- columns: j: int | None (BIGINT)
-- columns: k: None (None)

SELECT bi || ia AS a, ia || n AS b, ia || NULL AS c, ia || i AS d FROM t
-- columns: a: list[int] (ARRAY<BIGINT>)
-- columns: b: list[decimal.Decimal] (ARRAY<DECIMAL>)
-- columns: c: list[int] | None (ARRAY<INT>)
-- columns: d: list[int] (ARRAY<INT>)

SELECT i || $1 AS a, $2 || jb AS b, bi & $3 AS c, bi << $4 AS d, ba || $5 AS e, ts + $6 AS f FROM t
-- params: 1: str (TEXT)
-- params: 2: typing.Any (JSONB)
-- params: 3: int (BIGINT)
-- params: 4: int (INT)
-- params: 5: bytes (VARBINARY)
-- params: 6: datetime.timedelta (INTERVAL)
```

## An operand nothing types

No `&` takes a boolean, so the placeholder beside one stays untyped. An array keeps its type
when the appended value has none.

`schema.sql`:

```sql
CREATE TABLE t (b BOOLEAN NOT NULL, ia INT[] NOT NULL);
```

```sql
SELECT b & $1 AS a, ia || unlisted(1) AS b FROM t
-- columns: a: None (None)
-- columns: b: list[int] (ARRAY<INT>)
-- params: 1: None (None)
```
