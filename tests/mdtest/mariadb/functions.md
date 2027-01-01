# MariaDB functions

Each function MariaDB 12.3 has and MySQL 8.4 lacks is typed as the server reports it
(`CREATE TABLE ... AS SELECT`), and NULL where the server gives NULL for a non-NULL argument.

`schema.sql`:

```sql
CREATE TABLE g (
    geo GEOMETRY NOT NULL,
    line LINESTRING NOT NULL,
    s VARCHAR(20) NOT NULL,
    d DATE NOT NULL,
    dt DATETIME NOT NULL,
    doc JSON NOT NULL,
    v VECTOR(2) NOT NULL,
    n INT NOT NULL,
    dyn BLOB NOT NULL
);
```

```toml
[tool.sqlty]
dialect = "mariadb"
```

## Spatial

```sql
SELECT GEOMFROMTEXT(s) AS a, ENVELOPE(geo) AS b, CENTROID(geo) AS c, AREA(geo) AS d, GLENGTH(line) AS e, CONTAINS(geo, geo) AS f, NUMPOINTS(line) AS g, SRID(geo) AS h, ASTEXT(geo) AS i, ASWKB(geo) AS j FROM g
-- columns: a: bytes | None (GEOMETRY)
-- columns: b: bytes (GEOMETRY)
-- columns: c: bytes | None (GEOMETRY)
-- columns: d: float (DOUBLE)
-- columns: e: float | None (DOUBLE)
-- columns: f: int | None (INT)
-- columns: g: int | None (INT)
-- columns: h: int (INT)
-- columns: i: str (TEXT)
-- columns: j: bytes (VARBINARY)
-- rules: a: mariadb.spatial.geometry-parse / mariadb.spatial.geometry-parse
-- rules: b: mariadb.spatial.geometry / mariadb.spatial.geometry
-- rules: c: mariadb.spatial.geometry-nullable / mariadb.spatial.geometry-nullable
-- rules: d: mariadb.spatial.double / mariadb.spatial.double
-- rules: e: mariadb.spatial.double-nullable / mariadb.spatial.double-nullable
-- rules: f: mariadb.spatial.relation / mariadb.spatial.relation
-- rules: g: mariadb.spatial.int-nullable / mariadb.spatial.int-nullable
-- rules: h: mariadb.spatial.int / mariadb.spatial.int
-- rules: i: mariadb.spatial.text / mariadb.spatial.text
-- rules: j: mariadb.spatial.varbinary / mariadb.spatial.varbinary
```

## Strings, numbers and dates

```sql
SELECT CHR(n) AS a, SFORMAT(s, n) AS b, SYS_GUID() AS c, LENGTHB(s) AS d, CRC32C(s) AS e, ENCODE(s, s) AS f, DES_ENCRYPT(s, s) AS g, MONTHS_BETWEEN(d, d) AS h, TO_NUMBER(s) AS i, ADD_MONTHS(d, 1) AS j, ADD_MONTHS(dt, 1) AS k, TRUNC(dt, 'MM') AS l, UUID_V7() AS m, ROWNUM() AS o, NVL(s, s) AS p, NVL2(n, s, s) AS q, MEDIAN(n) OVER () AS r, VALUE(n) AS t FROM g
-- columns: a: str (TEXT)
-- columns: b: str | None (TEXT)
-- columns: c: str (TEXT)
-- columns: d: int (INT)
-- columns: e: int (UINT)
-- columns: f: bytes (VARBINARY)
-- columns: g: bytes | None (VARBINARY)
-- columns: h: float (DOUBLE)
-- columns: i: float | None (DOUBLE)
-- columns: j: datetime.date | None (DATE)
-- columns: k: datetime.datetime | None (DATETIME)
-- columns: l: datetime.datetime | None (DATETIME)
-- columns: m: str (UUID)
-- columns: o: int (UBIGINT)
-- columns: p: str (VARCHAR(20))
-- columns: q: str (VARCHAR(20))
-- columns: r: float | None (DOUBLE)
-- columns: t: int | None (INT)
-- rules: a: mariadb.strings.text / mariadb.strings.text
-- rules: b: mariadb.strings.text-nullable / mariadb.strings.text-nullable
-- rules: c: mariadb.strings.sys-guid / mariadb.strings.sys-guid
-- rules: d: mariadb.strings.int / mariadb.strings.int
-- rules: e: mariadb.strings.crc32c / mariadb.strings.crc32c
-- rules: f: mariadb.strings.varbinary / mariadb.strings.varbinary
-- rules: g: mariadb.strings.varbinary-nullable / mariadb.strings.varbinary-nullable
-- rules: h: mariadb.strings.double / mariadb.strings.double
-- rules: i: mariadb.strings.double-nullable / mariadb.strings.double-nullable
-- rules: j: mariadb.strings.add-months / mariadb.strings.add-months
-- rules: k: mariadb.strings.add-months / mariadb.strings.add-months
-- rules: l: mariadb.strings.trunc / mariadb.strings.trunc
-- rules: m: mariadb.strings.uuid / mariadb.strings.uuid
-- rules: o: mariadb.strings.rownum / mariadb.strings.rownum
-- rules: p: mariadb.strings.nvl / mariadb.strings.nvl
-- rules: q: mariadb.strings.nvl2 / mariadb.strings.nvl2
-- rules: r: mariadb.strings.median / mariadb.strings.median
-- rules: t: mariadb.strings.value / mariadb.strings.value

SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY n) OVER () AS mean, percentile_disc(0.5) WITHIN GROUP (ORDER BY n) OVER () AS value FROM g
-- rules: mean: mariadb.strings.percentile-cont / mariadb.strings.percentile-cont
-- rules: value: mariadb.strings.percentile-disc / mariadb.strings.percentile-disc
-- columns: mean: float | None (DOUBLE)
-- columns: value: int | None (INT)
```

## JSON and dynamic columns

```sql
SELECT JSON_DETAILED(doc) AS a, JSON_EQUALS(doc, doc) AS b, COLUMN_CREATE(1, s) AS c, COLUMN_EXISTS(dyn, 1) AS d, COLUMN_JSON(dyn) AS e, COLUMN_GET(dyn, 1 AS CHAR) AS f FROM g
-- columns: a: str | None (TEXT)
-- columns: b: int | None (INT)
-- columns: c: bytes | None (VARBINARY)
-- columns: d: int | None (INT)
-- columns: e: str | None (TEXT)
-- columns: f: str | None (CHAR)
-- rules: a: mariadb.json.text / mariadb.json.text
-- rules: b: mariadb.json.int / mariadb.json.int
-- rules: c: mariadb.json.dynamic-blob / mariadb.json.dynamic-blob
-- rules: d: mariadb.json.dynamic-int / mariadb.json.dynamic-int
-- rules: e: mariadb.json.dynamic-text / mariadb.json.dynamic-text
-- rules: f: - / mariadb.json.dynamic-get
```

```python
from sqlty import SQL

a = SQL("-- sql\nSELECT COLUMN_GET(dyn, 'x' AS INT) AS a, COLUMN_DELETE(dyn, 1) AS b FROM g")
```

## Vectors and replication

```sql
SELECT VEC_DISTANCE_COSINE(v, v) AS a, VEC_FROMTEXT(s) AS b, VEC_TOTEXT(v) AS c, BINLOG_GTID_POS(s, n) AS d, MASTER_GTID_WAIT(s) AS e FROM g
-- columns: a: float | None (DOUBLE)
-- columns: b: bytes (VECTOR)
-- columns: c: str (TEXT)
-- columns: d: str | None (TEXT)
-- columns: e: int (INT)
-- rules: a: mariadb.vectors.distance / mariadb.vectors.distance
-- rules: b: mariadb.vectors.fromtext / mariadb.vectors.fromtext
-- rules: c: mariadb.vectors.totext / mariadb.vectors.totext
-- rules: d: mariadb.replication.text / mariadb.replication.text
-- rules: e: mariadb.replication.wait / mariadb.replication.wait
```

## Key derivation

```sql
SELECT KDF(s, 'salt', 'info', 'hkdf') AS k FROM g
-- columns: k: bytes | None (VARBINARY)
-- rules: k: mariadb.strings.varbinary-nullable / mariadb.strings.varbinary-nullable
```
