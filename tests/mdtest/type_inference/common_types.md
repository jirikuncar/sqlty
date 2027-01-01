# Common types

Where one column or expression takes either of two values (`CASE`, `COALESCE`, set operations),
`CommonType` rules give its type, per dialect.

## PostgreSQL

```toml
[tool.sqlty]
dialect = "postgres"
```

`schema.sql`:

```sql
CREATE TABLE t (b BOOLEAN NOT NULL, s SMALLINT NOT NULL, i INT NOT NULL, n DECIMAL(5, 2) NOT NULL, r REAL NOT NULL, f DOUBLE PRECISION NOT NULL, tx TEXT NOT NULL, v VARCHAR(5) NOT NULL, c CHAR(3) NOT NULL, nm NAME NOT NULL, o OID NOT NULL, d DATE NOT NULL, ts TIMESTAMP NOT NULL, tz TIMESTAMPTZ NOT NULL, tm TIME NOT NULL, tt TIMETZ NOT NULL, iv INTERVAL NOT NULL, cn CIDR NOT NULL, ip INET NOT NULL, bi BIT(3) NOT NULL, vb VARBIT NOT NULL, ia INT[] NOT NULL, ba BIGINT[] NOT NULL);
```

```sql
SELECT CASE WHEN b THEN s ELSE i END AS a, CASE WHEN b THEN n ELSE r END AS b, CASE WHEN b THEN v ELSE tx END AS c, CASE WHEN b THEN v ELSE nm END AS d, CASE WHEN b THEN tx ELSE nm END AS e, CASE WHEN b THEN i ELSE o END AS f, CASE WHEN b THEN d ELSE ts END AS g, CASE WHEN b THEN tz ELSE d END AS h, CASE WHEN b THEN ia ELSE ba END AS i FROM t
-- columns: a: int (INT)
-- columns: b: float (FLOAT)
-- columns: c: str (TEXT)
-- columns: d: str (NAME)
-- columns: e: str (NAME)
-- columns: f: int (OID)
-- columns: g: datetime.datetime (TIMESTAMP)
-- columns: h: datetime.datetime (TIMESTAMPTZ)
-- columns: i: list[int] (ARRAY<BIGINT>)

-- `NULLIF(a, b)` is `a` as `a = b` reads it:
SELECT NULLIF(i, n) AS a, NULLIF(n, r) AS b, NULLIF(i, o) AS c, NULLIF(1, o) AS d, NULLIF(v, c) AS e, NULLIF(v, 'x') AS f, NULLIF(c, 'x') AS g, NULLIF(c, tx) AS h, NULLIF(tm, tt) AS i, NULLIF(tm, iv) AS j, NULLIF(bi, vb) AS k, NULLIF(cn, ip) AS l, NULLIF(ts, d) AS m FROM t
-- columns: a: decimal.Decimal | None (DECIMAL)
-- columns: b: float | None (DOUBLE)
-- columns: c: int | None (OID)
-- columns: d: int | None (OID)
-- columns: e: str | None (CHAR)
-- columns: f: str | None (TEXT)
-- columns: g: str | None (CHAR(3))
-- columns: h: str | None (TEXT)
-- columns: i: datetime.time | None (TIMETZ)
-- columns: j: datetime.timedelta | None (INTERVAL)
-- columns: k: str | None (VARBIT)
-- columns: l: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface | None (INET)
-- columns: m: datetime.datetime | None (TIMESTAMP)
```

## DuckDB

```toml
[tool.sqlty]
dialect = "duckdb"
```

`schema.sql`:

```sql
CREATE TABLE t (b BOOLEAN NOT NULL, i1 TINYINT NOT NULL, i2 SMALLINT NOT NULL, i8 BIGINT NOT NULL, h HUGEINT NOT NULL, u1 UTINYINT NOT NULL, u2 USMALLINT NOT NULL, u8 UBIGINT NOT NULL, uh UHUGEINT NOT NULL, n DECIMAL(5, 2) NOT NULL, r REAL NOT NULL, f DOUBLE NOT NULL);
```

```sql
SELECT CASE WHEN b THEN i1 ELSE u1 END AS a, CASE WHEN b THEN u2 ELSE i2 END AS b, CASE WHEN b THEN u8 ELSE i8 END AS c, CASE WHEN b THEN u1 ELSE u8 END AS d, CASE WHEN b THEN u8 ELSE uh END AS e, CASE WHEN b THEN h ELSE r END AS f, CASE WHEN b THEN f ELSE u1 END AS g, CASE WHEN b THEN u8 ELSE n END AS h, CASE WHEN b THEN h ELSE uh END AS i FROM t
-- columns: a: int (SMALLINT)
-- columns: b: int (INT)
-- columns: c: int (INT128)
-- columns: d: int (UBIGINT)
-- columns: e: int (UINT128)
-- columns: f: float (FLOAT)
-- columns: g: float (DOUBLE)
-- columns: h: decimal.Decimal (DECIMAL)
-- columns: i: int (INT128)
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE t (b BOOLEAN NOT NULL, i1 TINYINT NOT NULL, i4 INT NOT NULL, i8 BIGINT NOT NULL, u1 TINYINT UNSIGNED NOT NULL, u4 INT UNSIGNED NOT NULL, u8 BIGINT UNSIGNED NOT NULL, n DECIMAL(5, 2) NOT NULL, r FLOAT NOT NULL, ud DOUBLE UNSIGNED NOT NULL, y YEAR NOT NULL, bi BIT(3) NOT NULL, tx TEXT NOT NULL, v VARCHAR(5) NOT NULL, v2 VARCHAR(9) NOT NULL, d DATE NOT NULL, dt DATETIME NOT NULL, bl BLOB NOT NULL, j JSON NOT NULL);
```

```sql
SELECT CASE WHEN b THEN i1 ELSE u1 END AS a, CASE WHEN b THEN u4 ELSE i4 END AS b, CASE WHEN b THEN u8 ELSE i8 END AS c, CASE WHEN b THEN i4 ELSE n END AS d, CASE WHEN b THEN n ELSE r END AS e, CASE WHEN b THEN y ELSE i1 END AS f, CASE WHEN b THEN i4 ELSE y END AS g FROM t
-- columns: a: int (SMALLINT)
-- columns: b: int (BIGINT)
-- columns: c: decimal.Decimal (DECIMAL)
-- columns: d: decimal.Decimal (DECIMAL)
-- columns: e: float (FLOAT)
-- columns: f: int (SMALLINT)
-- columns: g: int (INT)

SELECT CASE WHEN b THEN bi ELSE u8 END AS a, CASE WHEN b THEN bi ELSE u4 END AS b, CASE WHEN b THEN i4 ELSE bi END AS c, CASE WHEN b THEN bi ELSE ud END AS d, CASE WHEN b THEN bi ELSE tx END AS e FROM t
-- columns: a: int (UBIGINT)
-- columns: b: int (UINT)
-- columns: c: decimal.Decimal (DECIMAL)
-- columns: d: float (DOUBLE)
-- columns: e: bytes (VARBINARY)

SELECT CASE WHEN b THEN v ELSE v2 END AS a, CASE WHEN b THEN d ELSE dt END AS b, CASE WHEN b THEN d ELSE bl END AS c, CASE WHEN b THEN i4 ELSE tx END AS d, CASE WHEN b THEN j ELSE v END AS e FROM t
-- columns: a: str (VARCHAR)
-- columns: b: datetime.datetime (DATETIME)
-- columns: c: bytes (VARBINARY)
-- columns: d: str (TEXT)
-- columns: e: str (TEXT)
```
