# PostgreSQL statistics and type I/O functions

The function tables of the PostgreSQL manual list neither the `pg_stat_*` functions nor the
input, output and send functions of the built-in types. SQLTy knows them from the manual's
monitoring chapter and from `pg_proc`.

`schema.sql`:

```sql
CREATE TYPE mood AS ENUM ('ok', 'bad');
CREATE TABLE sessions (
    id UUID PRIMARY KEY,
    parent UUID,
    n INTEGER NOT NULL,
    tags TEXT[] NOT NULL,
    during TSTZRANGE NOT NULL,
    mood mood NOT NULL
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Send and output functions

```sql
-- A send function gives the binary form of a value, an output function its text form, NULL
-- only for NULL.
SELECT uuid_send(id) AS sent, uuid_send(parent) AS nullable, get_byte(uuid_send(id), 0) AS shard, uuid_out(id) AS written FROM sessions
-- columns: sent: bytes (VARBINARY)
-- columns: nullable: bytes | None (VARBINARY)
-- columns: shard: int (INT)
-- columns: written: str (CSTRING)
-- rules: sent: postgres.io.send / postgres.io.send
-- rules: nullable: postgres.io.send / postgres.io.send
-- rules: shard: postgres.binary.int / postgres.binary.int
-- rules: written: postgres.io.output / postgres.io.output

-- Those of arrays, ranges, enums and rows take any type of their kind.
SELECT array_send(tags) AS a, range_send(during) AS r, enum_send(mood) AS e, record_send(sessions) AS w, array_out(tags) AS t FROM sessions
-- inferred: tuple[bytes, bytes, bytes, bytes, str]
```

## Input functions

```sql
-- Each gives a value of its type.
SELECT
    void_in('x') AS void_in,
    aclitemin('x') AS aclitem_in,
    int8in('x') AS bigint_in,
    bit_in('x', 0, -1) AS bit_in,
    boolin('x') AS boolean_in,
    box_in('x') AS box_in,
    bpcharin('x', 0, -1) AS char_in,
    cidin('x') AS cid_in,
    cidr_in('x') AS cidr_in,
    circle_in('x') AS circle_in,
    cstring_in('x') AS cstring_in,
    date_in('x') AS date_in,
    numeric_in('x', 0, -1) AS decimal_in,
    float8in('x') AS double_in,
    float4in('x') AS float_in,
    inet_in('x') AS inet_in,
    int4in('x') AS int_in,
    int2vectorin('x') AS int2vector_in,
    interval_in('x', 0, -1) AS interval_in,
    json_in('x') AS json_in,
    jsonb_in('x') AS jsonb_in,
    line_in('x') AS line_in,
    lseg_in('x') AS lseg_in,
    macaddr_in('x') AS macaddr_in,
    macaddr8_in('x') AS macaddr8_in,
    cash_in('x') AS money_in,
    namein('x') AS name_in,
    oidin('x') AS oid_in,
    oidvectorin('x') AS oidvector_in,
    path_in('x') AS path_in,
    pg_lsn_in('x') AS pg_lsn_in,
    pg_node_tree_in('x') AS pg_node_tree_in,
    pg_snapshot_in('x') AS pg_snapshot_in,
    point_in('x') AS point_in,
    poly_in('x') AS polygon_in,
    record_in('x', 0, -1) AS record_in,
    regclassin('x') AS regclass_in,
    regcollationin('x') AS regcollation_in,
    regconfigin('x') AS regconfig_in,
    regdictionaryin('x') AS regdictionary_in,
    regnamespacein('x') AS regnamespace_in,
    regoperin('x') AS regoper_in,
    regoperatorin('x') AS regoperator_in,
    regprocin('x') AS regproc_in,
    regprocedurein('x') AS regprocedure_in,
    regrolein('x') AS regrole_in,
    regtypein('x') AS regtype_in,
    int2in('x') AS smallint_in,
    textin('x') AS text_in,
    tidin('x') AS tid_in,
    time_in('x', 0, -1) AS time_in,
    timestamp_in('x', 0, -1) AS timestamp_in,
    timestamptz_in('x', 0, -1) AS timestamptz_in,
    timetz_in('x', 0, -1) AS timetz_in,
    tsqueryin('x') AS tsquery_in,
    tsvectorin('x') AS tsvector_in,
    txid_snapshot_in('x') AS txid_snapshot_in,
    uuid_in('x') AS uuid_in,
    byteain('x') AS varbinary_in,
    varbit_in('x', 0, -1) AS varbit_in,
    varcharin('x', 0, -1) AS varchar_in,
    xidin('x') AS xid_in,
    xid8in('x') AS xid8_in,
    xml_in('x') AS xml_in
-- rules: void_in: postgres.io.input-void / postgres.io.input-void
-- rules: aclitem_in: postgres.io.input-aclitem / postgres.io.input-aclitem
-- rules: bigint_in: postgres.io.input-bigint / postgres.io.input-bigint
-- rules: bit_in: postgres.io.input-bit / postgres.io.input-bit
-- rules: boolean_in: postgres.io.input-boolean / postgres.io.input-boolean
-- rules: box_in: postgres.io.input-box / postgres.io.input-box
-- rules: char_in: postgres.io.input-char / postgres.io.input-char
-- rules: cid_in: postgres.io.input-cid / postgres.io.input-cid
-- rules: cidr_in: postgres.io.input-cidr / postgres.io.input-cidr
-- rules: circle_in: postgres.io.input-circle / postgres.io.input-circle
-- rules: cstring_in: postgres.io.input-cstring / postgres.io.input-cstring
-- rules: date_in: postgres.io.input-date / postgres.io.input-date
-- rules: decimal_in: postgres.io.input-decimal / postgres.io.input-decimal
-- rules: double_in: postgres.io.input-double / postgres.io.input-double
-- rules: float_in: postgres.io.input-float / postgres.io.input-float
-- rules: inet_in: postgres.io.input-inet / postgres.io.input-inet
-- rules: int_in: postgres.io.input-int / postgres.io.input-int
-- rules: int2vector_in: postgres.io.input-int2vector / postgres.io.input-int2vector
-- rules: interval_in: postgres.io.input-interval / postgres.io.input-interval
-- rules: json_in: postgres.io.input-json / postgres.io.input-json
-- rules: jsonb_in: postgres.io.input-jsonb / postgres.io.input-jsonb
-- rules: line_in: postgres.io.input-line / postgres.io.input-line
-- rules: lseg_in: postgres.io.input-lseg / postgres.io.input-lseg
-- rules: macaddr_in: postgres.io.input-macaddr / postgres.io.input-macaddr
-- rules: macaddr8_in: postgres.io.input-macaddr8 / postgres.io.input-macaddr8
-- rules: money_in: postgres.io.input-money / postgres.io.input-money
-- rules: name_in: postgres.io.input-name / postgres.io.input-name
-- rules: oid_in: postgres.io.input-oid / postgres.io.input-oid
-- rules: oidvector_in: postgres.io.input-oidvector / postgres.io.input-oidvector
-- rules: path_in: postgres.io.input-path / postgres.io.input-path
-- rules: pg_lsn_in: postgres.io.input-pg-lsn / postgres.io.input-pg-lsn
-- rules: pg_node_tree_in: postgres.io.input-pg-node-tree / postgres.io.input-pg-node-tree
-- rules: pg_snapshot_in: postgres.io.input-pg-snapshot / postgres.io.input-pg-snapshot
-- rules: point_in: postgres.io.input-point / postgres.io.input-point
-- rules: polygon_in: postgres.io.input-polygon / postgres.io.input-polygon
-- rules: record_in: postgres.io.input-record / postgres.io.input-record
-- rules: regclass_in: postgres.io.input-regclass / postgres.io.input-regclass
-- rules: regcollation_in: postgres.io.input-regcollation / postgres.io.input-regcollation
-- rules: regconfig_in: postgres.io.input-regconfig / postgres.io.input-regconfig
-- rules: regdictionary_in: postgres.io.input-regdictionary / postgres.io.input-regdictionary
-- rules: regnamespace_in: postgres.io.input-regnamespace / postgres.io.input-regnamespace
-- rules: regoper_in: postgres.io.input-regoper / postgres.io.input-regoper
-- rules: regoperator_in: postgres.io.input-regoperator / postgres.io.input-regoperator
-- rules: regproc_in: postgres.io.input-regproc / postgres.io.input-regproc
-- rules: regprocedure_in: postgres.io.input-regprocedure / postgres.io.input-regprocedure
-- rules: regrole_in: postgres.io.input-regrole / postgres.io.input-regrole
-- rules: regtype_in: postgres.io.input-regtype / postgres.io.input-regtype
-- rules: smallint_in: postgres.io.input-smallint / postgres.io.input-smallint
-- rules: text_in: postgres.io.input-text / postgres.io.input-text
-- rules: tid_in: postgres.io.input-tid / postgres.io.input-tid
-- rules: time_in: postgres.io.input-time / postgres.io.input-time
-- rules: timestamp_in: postgres.io.input-timestamp / postgres.io.input-timestamp
-- rules: timestamptz_in: postgres.io.input-timestamptz / postgres.io.input-timestamptz
-- rules: timetz_in: postgres.io.input-timetz / postgres.io.input-timetz
-- rules: tsquery_in: postgres.io.input-tsquery / postgres.io.input-tsquery
-- rules: tsvector_in: postgres.io.input-tsvector / postgres.io.input-tsvector
-- rules: txid_snapshot_in: postgres.io.input-txid-snapshot / postgres.io.input-txid-snapshot
-- rules: uuid_in: postgres.io.input-uuid / postgres.io.input-uuid
-- rules: varbinary_in: postgres.io.input-varbinary / postgres.io.input-varbinary
-- rules: varbit_in: postgres.io.input-varbit / postgres.io.input-varbit
-- rules: varchar_in: postgres.io.input-varchar / postgres.io.input-varchar
-- rules: xid_in: postgres.io.input-xid / postgres.io.input-xid
-- rules: xid8_in: postgres.io.input-xid8 / postgres.io.input-xid8
-- rules: xml_in: postgres.io.input-xml / postgres.io.input-xml
-- columns: void_in: None (VOID)
-- columns: aclitem_in: str (ACLITEM)
-- columns: bigint_in: int (BIGINT)
-- columns: bit_in: str (BIT)
-- columns: boolean_in: bool (BOOLEAN)
-- columns: box_in: str (BOX)
-- columns: char_in: str (CHAR)
-- columns: cid_in: str (CID)
-- columns: cidr_in: ipaddress.IPv4Network | ipaddress.IPv6Network (CIDR)
-- columns: circle_in: str (CIRCLE)
-- columns: cstring_in: str (CSTRING)
-- columns: date_in: datetime.date (DATE)
-- columns: decimal_in: decimal.Decimal (DECIMAL)
-- columns: double_in: float (DOUBLE)
-- columns: float_in: float (FLOAT)
-- columns: inet_in: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface (INET)
-- columns: int_in: int (INT)
-- columns: int2vector_in: str (INT2VECTOR)
-- columns: interval_in: datetime.timedelta (INTERVAL)
-- columns: json_in: typing.Any (JSON)
-- columns: jsonb_in: typing.Any (JSONB)
-- columns: line_in: str (LINE)
-- columns: lseg_in: str (LSEG)
-- columns: macaddr_in: str (MACADDR)
-- columns: macaddr8_in: str (MACADDR8)
-- columns: money_in: str (MONEY)
-- columns: name_in: str (NAME)
-- columns: oid_in: int (OID)
-- columns: oidvector_in: str (OIDVECTOR)
-- columns: path_in: str (PATH)
-- columns: pg_lsn_in: str (PG_LSN)
-- columns: pg_node_tree_in: str (PG_NODE_TREE)
-- columns: pg_snapshot_in: str (PG_SNAPSHOT)
-- columns: point_in: str (POINT)
-- columns: polygon_in: str (POLYGON)
-- columns: record_in: tuple[typing.Any, ...] (RECORD)
-- columns: regclass_in: str (REGCLASS)
-- columns: regcollation_in: str (REGCOLLATION)
-- columns: regconfig_in: str (REGCONFIG)
-- columns: regdictionary_in: str (REGDICTIONARY)
-- columns: regnamespace_in: str (REGNAMESPACE)
-- columns: regoper_in: str (REGOPER)
-- columns: regoperator_in: str (REGOPERATOR)
-- columns: regproc_in: str (REGPROC)
-- columns: regprocedure_in: str (REGPROCEDURE)
-- columns: regrole_in: str (REGROLE)
-- columns: regtype_in: str (REGTYPE)
-- columns: smallint_in: int (SMALLINT)
-- columns: text_in: str (TEXT)
-- columns: tid_in: str (TID)
-- columns: time_in: datetime.time (TIME)
-- columns: timestamp_in: datetime.datetime (TIMESTAMP)
-- columns: timestamptz_in: datetime.datetime (TIMESTAMPTZ)
-- columns: timetz_in: datetime.time (TIMETZ)
-- columns: tsquery_in: str (TSQUERY)
-- columns: tsvector_in: str (TSVECTOR)
-- columns: txid_snapshot_in: str (TXID_SNAPSHOT)
-- columns: uuid_in: uuid.UUID (UUID)
-- columns: varbinary_in: bytes (VARBINARY)
-- columns: varbit_in: str (VARBIT)
-- columns: varchar_in: str (VARCHAR)
-- columns: xid_in: str (XID)
-- columns: xid8_in: str (XID8)
-- columns: xml_in: str (XML)

-- The types PostgreSQL 19 added.
SELECT
    oid8in('x') AS oid8_in,
    regdatabasein('x') AS regdatabase_in
-- rules: oid8_in: postgres.io.input-oid8 / postgres.io.input-oid8
-- rules: regdatabase_in: postgres.io.input-regdatabase / postgres.io.input-regdatabase

-- These are known, but SQLTy has no type for a `jsonpath` or for a type an argument names.
SELECT
    jsonpath_in('$.a') AS jsonpath_in,
    enum_in('ok', 'mood'::regtype) AS enum_in,
    array_in('{1,2}', 23, -1) AS array_in,
    domain_in('a', 1, -1) AS domain_in
-- rules: jsonpath_in: postgres.io.input-untyped / postgres.io.input-untyped
-- rules: enum_in: postgres.io.input-untyped / postgres.io.input-untyped
-- rules: array_in: postgres.io.input-untyped / postgres.io.input-untyped
-- rules: domain_in: postgres.io.input-untyped / postgres.io.input-untyped

-- The one-byte `"char"` is not `character`.
SELECT charin('a') AS c
-- columns: c: str ("CHAR")
-- rules: c: postgres.io.input-char-byte / postgres.io.input-char-byte
```

## Statistics functions

```sql
-- A counter is zero for an object without statistics. A time is NULL when nothing happened.
SELECT pg_stat_get_numscans(c.oid) AS scans, pg_stat_get_db_session_time(1) AS spent, pg_stat_have_stats('database', 1, 0) AS known, pg_stat_get_db_numbackends(1) AS backends, pg_stat_get_last_vacuum_time(c.oid) AS vacuumed FROM pg_class c
-- columns: scans: int (BIGINT)
-- columns: spent: float (DOUBLE)
-- columns: known: bool (BOOLEAN)
-- columns: backends: int (INT)
-- columns: vacuumed: datetime.datetime | None (TIMESTAMPTZ)
-- rules: scans: postgres.statistics.bigint / postgres.statistics.bigint
-- rules: spent: postgres.statistics.double / postgres.statistics.double
-- rules: known: postgres.statistics.boolean / postgres.statistics.boolean
-- rules: backends: postgres.statistics.int / postgres.statistics.int
-- rules: vacuumed: postgres.statistics.timestamptz / postgres.statistics.timestamptz

-- A function without statistics, and a database without checksums, count NULL.
SELECT pg_stat_get_function_calls(1) AS calls, pg_stat_get_function_total_time(1) AS spent, pg_stat_get_db_checksum_failures(1) AS failures
-- columns: calls: int | None (BIGINT)
-- columns: spent: float | None (DOUBLE)
-- columns: failures: int | None (BIGINT)
-- rules: calls: postgres.statistics.bigint-nullable / postgres.statistics.bigint-nullable
-- rules: spent: postgres.statistics.double-nullable / postgres.statistics.double-nullable
-- rules: failures: postgres.statistics.bigint-nullable / postgres.statistics.bigint-nullable

-- A backend may be gone, and its query is a message when it cannot be shown.
SELECT pg_stat_get_backend_pid(1) AS pid, pg_stat_get_backend_dbid(1) AS db, pg_stat_get_backend_client_addr(1) AS addr, pg_stat_get_backend_wait_event(1) AS event, pg_stat_get_backend_activity(1) AS query
-- columns: pid: int | None (INT)
-- columns: db: int | None (OID)
-- columns: addr: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface | None (INET)
-- columns: event: str | None (TEXT)
-- columns: query: str (TEXT)
-- rules: pid: postgres.statistics.int-nullable / postgres.statistics.int-nullable
-- rules: db: postgres.statistics.oid / postgres.statistics.oid
-- rules: addr: postgres.statistics.inet / postgres.statistics.inet
-- rules: event: postgres.statistics.text-nullable / postgres.statistics.text-nullable
-- rules: query: postgres.statistics.text / postgres.statistics.text

SELECT pg_stat_clear_snapshot() AS cleared, pg_stat_reset() AS reset, pg_stat_get_wal() AS wal
-- columns: cleared: None (VOID)
-- columns: reset: None (VOID)
-- columns: wal: tuple[typing.Any, ...] | None (RECORD)
-- rules: cleared: postgres.statistics.void / postgres.statistics.void
-- rules: reset: postgres.statistics.void / postgres.statistics.void
-- rules: wal: postgres.statistics.record / postgres.statistics.record

-- One that returns rows is read in `FROM`.
SELECT a.pid, a.query FROM pg_stat_get_activity(NULL) a
-- inferred: tuple[int | None, str | None]

SELECT b FROM pg_stat_get_backend_idset() b
-- inferred: tuple[int]
```

## Checks

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

```python
from sqlty import SQL

shard = SQL[tuple[int]]("--sql\nSELECT get_byte(uuid_send(id), 0) AS shard FROM sessions")
fresh = SQL[tuple[None]]("--sql\nSELECT pg_stat_clear_snapshot()")
idle = "--sql\nSELECT 1 AS x FROM sessions WHERE uuid_out(id) IS NULL"
```

Their arguments are checked as those of any built-in function.

```python
# error: [argument-count-mismatch] "`uuid_send` takes 1 argument, got 2: uuid_send(uuid) -> bytea"
count = "--sql\nSELECT uuid_send(id, 1) AS x FROM sessions"
# error: [rejected-query] "no PostgreSQL `int4send` takes (UUID)"
kind = "--sql\nSELECT int4send(id) AS x FROM sessions"
```

An input function takes a `cstring`, which PostgreSQL makes of a literal but not of a `text`.

```python
# error: [rejected-query] "no PostgreSQL `uuid_in` takes (TEXT)"
uncast = "--sql\nSELECT uuid_in(n::text) AS x FROM sessions"
# error: [rejected-query] "no PostgreSQL `int4in` takes (INT)"
number = "--sql\nSELECT int4in(n) AS x FROM sessions"
cast = "--sql\nSELECT id FROM sessions WHERE id = uuid_in(md5(n::text)::cstring)"
```

No query can call a receive function: its argument is `internal`, a type no expression has.

```python
# error: [unknown-function] "function `uuid_recv` is not known to sqlty"
received = "--sql\nSELECT uuid_recv(id) AS x FROM sessions"
```
