# MariaDB

`mariadb` reads queries as `mysql` does and differs where MariaDB 12.3 differs from
MySQL 8.4: `RETURNING`, sequences, its own column types and functions, and MySQL syntax
it rejects.

`schema.sql`:

```sql
CREATE TABLE users (
    id INT AUTO_INCREMENT PRIMARY KEY,
    name VARCHAR(50) NOT NULL,
    nick VARCHAR(50),
    ip INET6,
    ip4 INET4,
    token UUID NOT NULL DEFAULT UUID(),
    embedding VECTOR(3),
    doc JSON
);
CREATE SEQUENCE ids;
CREATE SEQUENCE big AS BIGINT UNSIGNED;
CREATE SEQUENCE `odd name`;
```

```toml
[tool.sqlty]
dialect = "mariadb"
schema = "schema.sql"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

## `RETURNING`

`INSERT`, `REPLACE` and `DELETE` return the rows they write; `UPDATE` has no `RETURNING`.

```sql
INSERT INTO users (name) VALUES (%s) RETURNING id, name
-- columns: id: int (INT)
-- columns: name: str (VARCHAR(50))

REPLACE INTO users (id, name) VALUES (%(id)s, %(name)s) RETURNING id
-- columns: id: int (INT)

DELETE FROM users WHERE id = %s RETURNING nick
-- columns: nick: str | None (VARCHAR(50))
```

```python
from sqlty import SQL

# error: [rejected-query] "MariaDB has no `UPDATE ... RETURNING`"
a = SQL("-- sql\nUPDATE users SET name = %s WHERE id = %s RETURNING id")
```

## Sequences

`NEXT VALUE FOR` and `NEXTVAL` never give NULL; `PREVIOUS VALUE FOR` and `LASTVAL` are
NULL before the session's first `NEXTVAL`, and `SETVAL` when it does not move the sequence.

```sql
SELECT NEXT VALUE FOR ids AS a, NEXTVAL(ids) AS b, PREVIOUS VALUE FOR ids AS c, LASTVAL(ids) AS d, SETVAL(ids, 100) AS e, NEXT VALUE FOR big AS f, NEXT VALUE FOR `odd name` AS g
-- columns: a: int (BIGINT)
-- columns: b: int (BIGINT)
-- columns: c: int | None (BIGINT)
-- columns: d: int | None (BIGINT)
-- columns: e: int | None (BIGINT)
-- columns: f: int (UBIGINT)
-- columns: g: int (BIGINT)
-- rules: a: mariadb.sequences.nextval / mariadb.sequences.nextval
-- rules: b: mariadb.sequences.nextval / mariadb.sequences.nextval
-- rules: c: mariadb.sequences.lastval / mariadb.sequences.lastval
-- rules: d: mariadb.sequences.lastval / mariadb.sequences.lastval
-- rules: e: mariadb.sequences.lastval / mariadb.sequences.lastval
-- rules: f: mariadb.sequences.nextval / mariadb.sequences.nextval
-- rules: g: mariadb.sequences.nextval / mariadb.sequences.nextval
```

```python
from sqlty import SQL

# error: [unknown-table] "sequence `missing` is not defined in the schema"
a = SQL("-- sql\nSELECT NEXT VALUE FOR missing AS a")
# error: [unknown-table] "sequence `missing` is not defined in the schema"
b = SQL("-- sql\nSELECT NEXTVAL(missing) AS a")
```

Without an alias, the column is named by the text as written.

```sql
SELECT NEXT VALUE FOR ids, previous  value for ids, id + 1 FROM users
-- columns: NEXT VALUE FOR ids: int (BIGINT)
-- columns: previous  value for ids: int | None (BIGINT)
-- columns: id + 1: int (INT)
```

## Column types

PyMySQL returns `UUID`, `INET4` and `INET6` as strings and `VECTOR` as bytes.

```sql
SELECT token, ip, ip4, embedding FROM users
-- columns: token: str (UUID)
-- columns: ip: str | None (INET6)
-- columns: ip4: str | None (INET4)
-- columns: embedding: bytes | None (VECTOR(3))
```

## Functions

A function only MariaDB has is typed; one only MySQL has is unknown.

```sql
SELECT NVL(nick, name) AS a, SYS_GUID() AS b, JSON_DETAILED(doc) AS c, VEC_DISTANCE_EUCLIDEAN(embedding, embedding) AS d, NATURAL_SORT_KEY(name) AS e FROM users
-- columns: a: str (VARCHAR(50))
-- columns: b: str (TEXT)
-- columns: c: str | None (TEXT)
-- columns: d: float | None (DOUBLE)
-- columns: e: str (TEXT)
```

```python
from sqlty import SQL

# error: [unknown-function] "function `any_value` is not known to sqlty, so its result is untyped"
a = SQL("-- sql\nSELECT ANY_VALUE(name) AS x FROM users")
# error: [unknown-function] "function `uuid_to_bin` is not known to sqlty, so its result is untyped"
b = SQL("-- sql\nSELECT UUID_TO_BIN(token) AS x FROM users")
```

`DATE_ADD` and `DATE_SUB` take an `INTERVAL`, and the geometry constructors give bytes.

```sql
SELECT DATE_ADD(NOW(), INTERVAL 1 DAY) AS a, DATE_SUB(CURDATE(), INTERVAL 1 DAY) AS b, GET_FORMAT(DATE, 'USA') AS c, POINT(1, 2) AS d, LINESTRING(POINT(1, 1), POINT(2, 2)) AS e
-- columns: a: datetime.datetime | None (DATETIME)
-- columns: b: datetime.date | None (DATE)
-- columns: c: str | None (TEXT)
-- columns: d: bytes (POINT)
-- columns: e: bytes | None (GEOMETRY)
```

## MySQL syntax MariaDB rejects

```python
from sqlty import SQL

# error: [rejected-query] "MariaDB has no `->>` operator; use JSON_UNQUOTE(JSON_EXTRACT(...))"
a = SQL("-- sql\nSELECT doc->>'$.a' AS x FROM users")
# error: [rejected-query] "MariaDB has no `->` operator; use JSON_EXTRACT(...)"
b = SQL("-- sql\nSELECT doc->'$.a' AS x FROM users")
# error: [rejected-query] "MariaDB has no `CAST(... AS JSON)`"
c = SQL("-- sql\nSELECT CAST(name AS JSON) AS x FROM users")
# error: [rejected-query] "MariaDB has no `LATERAL`"
d = SQL("-- sql\nSELECT l.n FROM users, LATERAL (SELECT users.name AS n) AS l")
# error: [rejected-query] "MariaDB has no `VALUES ROW(...)`"
e = SQL("-- sql\nSELECT * FROM (VALUES ROW(1, 2)) AS v (a, b)")
# error: [rejected-query] "MariaDB has no `JSON_VALUE(... RETURNING type)`"
f = SQL("-- sql\nSELECT JSON_VALUE(doc, '$.a' RETURNING SIGNED) AS x FROM users")
```

## Names and the marker

Names are checked as in MySQL, and MariaDB reads `--sql` as an expression, as MySQL does.

```python
from sqlty import SQL

# error: [unknown-column] "column `nope` does not exist in `users`"
a = SQL("-- sql\nSELECT nope FROM users")
# error: [mysql-sql-marker] "MySQL reads "--sql" as an expression, not a comment; use "-- sql""
b = SQL("--sql\nSELECT id FROM users")
```

## Table definitions

`schema.sql`:

```sql
CREATE SEQUENCE ids;
CREATE TABLE prices (
    id BIGINT DEFAULT NEXT VALUE FOR ids PRIMARY KEY,
    embedding VECTOR(3) NOT NULL,
    price INT NOT NULL,
    twice INT AS (price * 2) PERSISTENT,
    since TIMESTAMP(6) GENERATED ALWAYS AS ROW START,
    until TIMESTAMP(6) GENERATED ALWAYS AS ROW END,
    KEY by_price (price) IGNORED,
    VECTOR INDEX (embedding) M=6 DISTANCE=euclidean,
    PERIOD FOR SYSTEM_TIME (since, until)
) WITH SYSTEM VERSIONING;
CREATE TABLE notes (
    VECTOR INDEX (embedding),
    embedding VECTOR(3) NOT NULL
);
```

```sql
SELECT * FROM prices
-- columns: id: int (BIGINT)
-- columns: embedding: bytes (VECTOR(3))
-- columns: price: int (INT)
-- columns: twice: int | None (INT)
-- columns: since: datetime.datetime (TIMESTAMPTZ(6))
-- columns: until: datetime.datetime (TIMESTAMPTZ(6))

SELECT * FROM notes
-- columns: embedding: bytes (VECTOR(3))
```

### Columns named as an option

`IGNORED` and `PERSISTENT` are also names a column may have.

`schema.sql`:

```sql
CREATE TABLE flags (
    id INT PRIMARY KEY,
    ignored BOOLEAN NOT NULL,
    persistent INT NOT NULL,
    total INT AS (id + 1) PERSISTENT NOT NULL,
    KEY by_flag (ignored, persistent) USING BTREE NOT IGNORED
);
CREATE INDEX by_id ON flags (id) IGNORED;
CREATE VIEW kept AS SELECT id, ignored, abs(id) persistent FROM flags;
CREATE TABLE added (id INT PRIMARY KEY);
ALTER TABLE added ADD ignored BOOLEAN NOT NULL;
```

```sql
SELECT id, ignored, persistent, total FROM flags
-- columns: id: int (INT)
-- columns: ignored: bool (BOOLEAN)
-- columns: persistent: int (INT)
-- columns: total: int (INT)

SELECT ignored, persistent FROM kept
-- columns: ignored: bool (BOOLEAN)
-- columns: persistent: int (INT)

SELECT ignored FROM added
-- columns: ignored: bool (BOOLEAN)
```

## Drivers

The drivers that connect to MySQL connect to MariaDB, and their calls are checked the same.
PyMySQL is the reference driver: `TIME` is a duration, `BIT` is bytes.

```python
import rustmy
from django.db import connection
from sqlalchemy import Connection, text


def find(sql: Connection) -> None:
    conn = rustmy.connect(host="x")
    cur = conn.cursor()
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
    cur.execute("SELECT id FROM users WHERE name = %s", ("a", "b"))
    cur.execute("SELECT id FROM users WHERE name = %s", ("a",))
    # error: [extra-param] "call passes extra parameter 'idd'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    sql.execute(text("SELECT id FROM users WHERE id = :id"), {"idd": 1})
    sql.execute(text("SELECT id FROM users WHERE id = :id"), {"id": 1})
    with connection.cursor() as cursor:
        # error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
        cursor.execute("SELECT id FROM users WHERE id = %s", [1, 2])
```

```sql
SELECT TIMEDIFF('10:00:00', '09:00:00') AS t, CAST('10:00:00' AS TIME) AS c
-- columns: t: datetime.timedelta (TIME)
-- columns: c: datetime.timedelta | None (TIME)
```
