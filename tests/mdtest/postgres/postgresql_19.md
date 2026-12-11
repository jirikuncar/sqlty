# PostgreSQL 18 and 19 additions

The functions, types and query syntax PostgreSQL 18 and 19 add are typed as the server
types them. A database whose `version` allows an older server reports them
([database versions](../check/database_versions.md)).

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    email TEXT UNIQUE NOT NULL,
    name TEXT,
    born DATE NOT NULL,
    avatar BYTEA,
    scores INTEGER[] NOT NULL,
    during INT4RANGE NOT NULL,
    free INT4MULTIRANGE NOT NULL
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Functions

```sql
-- `error_on_null` returns its argument and raises instead of returning NULL.
SELECT error_on_null(name) AS name FROM users
-- columns: name: str (TEXT)

-- `random(min, max)` takes and returns dates and timestamps.
SELECT random(born, born + 30) AS d, random(now(), now() + INTERVAL '1 day') AS t, random(LOCALTIMESTAMP, LOCALTIMESTAMP) AS l FROM users
-- columns: d: datetime.date (DATE)
-- columns: t: datetime.datetime (TIMESTAMPTZ)
-- columns: l: datetime.datetime (TIMESTAMP)

SELECT tid_block(ctid) AS block, tid_offset(ctid) AS line FROM users
-- columns: block: int (BIGINT)
-- columns: line: int (INT)

SELECT uuidv4() AS a, uuidv7() AS b, uuidv7(INTERVAL '1 hour') AS c, casefold(name) AS folded FROM users
-- columns: a: uuid.UUID (UUID)
-- columns: b: uuid.UUID (UUID)
-- columns: c: uuid.UUID (UUID)
-- columns: folded: str | None (TEXT)

SELECT array_sort(scores) AS sorted, array_reverse(scores) AS reversed, crc32(avatar) AS crc, crc32c(avatar) AS crcc, reverse(avatar) AS backwards, gamma(2.5) AS g, lgamma(2.5) AS lg FROM users
-- columns: sorted: list[int] (ARRAY<INT>)
-- columns: reversed: list[int] (ARRAY<INT>)
-- columns: crc: int | None (BIGINT)
-- columns: crcc: int | None (BIGINT)
-- columns: backwards: bytes | None (VARBINARY)
-- columns: g: float (DOUBLE)
-- columns: lg: float (DOUBLE)

SELECT to_regdatabase('postgres') AS db, 'postgres'::regdatabase AS named, 5::oid8 AS big
-- columns: db: str | None (REGDATABASE)
-- columns: named: str (REGDATABASE)
-- columns: big: str (OID8)

SELECT pg_numa_available() AS numa, has_largeobject_privilege(1::oid, 'SELECT') AS lo, pg_get_acl('pg_class'::regclass, 1259, 0) AS acl, pg_get_sequence_data('users') AS seq, pg_get_multixact_stats() AS mx
-- columns: numa: bool (BOOLEAN)
-- columns: lo: bool | None (BOOLEAN)
-- columns: acl: list[str] | None (ARRAY<ACLITEM>)
-- columns: seq: tuple[typing.Any, ...] | None (RECORD)
-- columns: mx: tuple[typing.Any, ...] (RECORD)

SELECT pg_restore_relation_stats('schemaname', 'public', 'relname', 'users', 'reltuples', 1.0::real) AS restored, pg_clear_relation_stats('public', 'users') AS cleared
-- columns: restored: bool (BOOLEAN)
-- columns: cleared: None (VOID)
```

## Rules

```sql
SELECT error_on_null(name) AS a, tid_block(ctid) AS b, tid_offset(ctid) AS c, uuidv7() AS d, casefold(name) AS e, array_sort(scores) AS f, crc32(avatar) AS g, reverse(avatar) AS h, gamma(2.5) AS i, to_regdatabase('postgres') AS j, range_minus_multi(during, during) AS k, pg_numa_available() AS l, has_largeobject_privilege(1::oid, 'SELECT') AS m, pg_get_acl('pg_class'::regclass, 1259, 0) AS n, pg_get_loaded_modules() AS o, pg_ls_summariesdir() AS p, pg_get_sequence_data('users') AS q, pg_restore_relation_stats('schemaname', 'public') AS r, pg_clear_relation_stats('public', 'users') AS s FROM users
-- rules: a: postgres.conditional.error-on-null / postgres.conditional.error-on-null
-- rules: b: postgres.system.tid-block / postgres.system.tid-block
-- rules: c: postgres.system.tid-offset / postgres.system.tid-offset
-- rules: d: postgres.uuid.versioned / postgres.uuid.versioned
-- rules: e: postgres.string.casefold / postgres.string.casefold
-- rules: f: postgres.array.reordered / postgres.array.reordered
-- rules: g: postgres.binary.crc / postgres.binary.crc
-- rules: h: postgres.binary.reverse / postgres.binary.reverse
-- rules: i: postgres.math.gamma / postgres.math.gamma
-- rules: j: postgres.system.regdatabase-nullable / postgres.system.regdatabase-nullable
-- rules: k: postgres.range.minus-multi / postgres.range.minus-multi
-- rules: l: postgres.system.numa-available / postgres.system.numa-available
-- rules: m: postgres.system.largeobject-privilege / postgres.system.largeobject-privilege
-- rules: n: postgres.system.acl-nullable / postgres.system.acl-nullable
-- rules: o: postgres.system.record / postgres.system.record
-- rules: p: postgres.admin.summaries-directory / postgres.admin.summaries-directory
-- rules: q: postgres.sequence.data-nullable / postgres.sequence.data-nullable
-- rules: r: postgres.admin.statistics-restore / postgres.admin.statistics-restore
-- rules: s: postgres.admin.statistics-clear / postgres.admin.statistics-clear
```

## Range subtraction with gaps

`range_minus_multi` and `multirange_minus_multi` return a set of the ranges left.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
driver = "psycopg"
```

```sql
SELECT r FROM users, range_minus_multi(during, int4range(3, 4)) AS r
-- columns: r: psycopg.types.range.Range[int] (INT4RANGE)

SELECT m FROM users, multirange_minus_multi(free, free) AS m
-- columns: m: psycopg.types.multirange.Multirange[int] (INT4MULTIRANGE)
```

## oid8 with asyncpg

psycopg loads `oid8` as text, asyncpg as an integer.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
driver = "asyncpg"
```

```sql
SELECT 5::oid8 AS big, 'postgres'::regdatabase AS db
-- columns: big: int (OID8)
-- columns: db: str (REGDATABASE)
```

## ON CONFLICT DO SELECT

`DO SELECT` returns the conflicting row instead of nothing, optionally locked, and only
where its `WHERE` holds. `RETURNING` reads the target, as after `DO UPDATE`.

```sql
INSERT INTO users (id, email, born, scores, during, free) VALUES (1, 'a@example.com', '2000-01-01', '{}', '[1,2)', '{}')
ON CONFLICT (email) DO SELECT
RETURNING id, name
-- columns: id: int (INT)
-- columns: name: str | None (TEXT)

INSERT INTO users (id, email, name, born, scores, during, free) VALUES (1, 'a@example.com', 'Ada', '2000-01-01', '{}', '[1,2)', '{}')
ON CONFLICT (email) DO SELECT
RETURNING name
-- columns: name: str | None (TEXT)

INSERT INTO users (id, email, born, scores, during, free) VALUES (1, $1, '2000-01-01', '{}', '[1,2)', '{}')
ON CONFLICT (email) DO SELECT FOR NO KEY UPDATE WHERE users.name = $2
RETURNING id
-- inferred: tuple[int]
-- params: 1: str (TEXT) NOT NULL
-- params: 2: str (TEXT)

WITH upserted AS (
    INSERT INTO users (id, email, born, scores, during, free) VALUES (1, 'a@example.com', '2000-01-01', '{}', '[1,2)', '{}')
    ON CONFLICT (email) DO SELECT FOR SHARE
    RETURNING id
)
SELECT id FROM upserted
-- inferred: tuple[int]
```

`DO SELECT` without `ON CONFLICT` is a rule's action, left as written.

```python
# error:
rule = "--sql\nCREATE RULE r AS ON INSERT TO users DO SELECT 1"
```
