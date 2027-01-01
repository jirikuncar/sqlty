# SQLite functions

Built-in [core](https://www.sqlite.org/lang_corefunc.html),
[date](https://www.sqlite.org/lang_datefunc.html),
[math](https://www.sqlite.org/lang_mathfunc.html) and
[JSON](https://www.sqlite.org/json1.html) functions. SQLite has no date type:
the date functions return text, or `NULL` for a value that is not a date.

`schema.sql`:

```sql
CREATE TABLE events (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    note TEXT,
    happened TEXT NOT NULL,
    ratio REAL NOT NULL
);
```

```toml
[tool.sqlty]
dialect = "sqlite"
```

## Control flow

```sql
SELECT IIF(id > 1, name, note) AS a, IIF(id > 1, 'big', 'small') AS b, IFNULL(note, name) AS c FROM events
-- columns: a: str | None (TEXT)
-- columns: b: typing.Literal['big', 'small'] (None)
-- columns: c: str (TEXT)

-- `if` is an alias for `iif` since SQLite 3.48.
SELECT IF(id > 1, name, note) AS a FROM events
-- columns: a: str | None (TEXT)
```

## Dates and times

```sql
SELECT date(happened) AS a, time(happened) AS b, datetime(happened, '+1 day') AS c, strftime('%Y', happened) AS d, julianday(happened) AS e, unixepoch(happened) AS f FROM events
-- columns: a: str | None (TEXT)
-- columns: b: str | None (TEXT)
-- columns: c: str | None (TEXT)
-- columns: d: str | None (TEXT)
-- columns: e: float | None (DOUBLE)
-- columns: f: int | None (BIGINT)
```

### The current time

With no argument, or `'now'` alone, `date`, `time`, `datetime`, `julianday` and
`unixepoch` read the current time, which is always a date. A modifier can be one
SQLite does not read, and `strftime` a format it does not, so those stay nullable.

```sql
SELECT date() AS a, time('now') AS b, datetime('NOW') AS c, julianday() AS d, unixepoch('now') AS e, datetime('now', 'localtime') AS f, strftime('%Y', 'now') AS g, date('now ') AS h
-- columns: a: str (TEXT)
-- columns: b: str (TEXT)
-- columns: c: str (TEXT)
-- columns: d: float (DOUBLE)
-- columns: e: int (BIGINT)
-- columns: f: str | None (TEXT)
-- columns: g: str | None (TEXT)
-- columns: h: str | None (TEXT)
```

## Functions that read NULL as a value

`hex`, `char`, `zeroblob` and `json_quote` return a value for a NULL argument, and `json_set` its
document for a NULL path, so none proves that argument.

```sql
SELECT hex(note) AS a, char(NULL) AS b, zeroblob(NULL) AS c, json_quote(note) AS d, json_set('{}', note, 1) AS e, json_set(note, '$.a', 1) AS f FROM events
-- columns: a: str (TEXT)
-- columns: b: str (TEXT)
-- columns: c: bytes (BLOB)
-- columns: d: str (TEXT)
-- columns: e: str (TEXT)
-- columns: f: str | None (TEXT)
SELECT CASE WHEN hex(note) IS NOT NULL THEN note ELSE '' END AS a, iif(json_set('{}', note, 1) IS NOT NULL, note, '') AS b FROM events
-- inferred: tuple[str | None, str | None]
```

`json_type`, `json_array_length` and `json_remove` are NULL where a path finds nothing, `unicode`
for an empty text and `sign` for a text that is no number.

```sql
SELECT json_type('{}') AS a, json_type('{}', '$.a') AS b, json_array_length('[]') AS c, json_array_length('[]', '$.a') AS d, json_remove('{}', '$') AS e, jsonb_remove('{}', '$') AS f, unicode(name) AS g, sign(name) AS h, sign(id) AS i FROM events
-- columns: a: str (TEXT)
-- columns: b: str | None (TEXT)
-- columns: c: int (BIGINT)
-- columns: d: int | None (BIGINT)
-- columns: e: str | None (TEXT)
-- columns: f: bytes | None (BLOB)
-- columns: g: int | None (BIGINT)
-- columns: h: int | None (BIGINT)
-- columns: i: int (BIGINT)
-- rules: a: sqlite.json.text / sqlite.json.text
-- rules: b: sqlite.json.path-text / sqlite.json.path-text
-- rules: c: sqlite.json.bigint / sqlite.json.bigint
-- rules: d: sqlite.json.path-bigint / sqlite.json.path-bigint
-- rules: e: sqlite.json.path-text / sqlite.json.path-text
-- rules: f: sqlite.json.path-blob / sqlite.json.path-blob
-- rules: g: sqlite.scalar.bigint-nullable / sqlite.scalar.bigint-nullable
-- rules: h: sqlite.scalar.bigint-nullable / sqlite.scalar.bigint-nullable
-- rules: i: sqlite.scalar.bigint / sqlite.scalar.bigint
```

## Strings, numbers, JSON, percentiles and blobs

`printf` and `format` return NULL instead of an empty string, so `printf('%s', name)` is
NULL for an empty `name`.

```sql
SELECT ltrim(name) AS a, hex(name) AS b, printf('%d', id) AS c, instr(name, 'a') AS d, typeof(note) AS e, concat_ws(',', name, note) AS f FROM events
-- columns: a: str (TEXT)
-- columns: b: str (TEXT)
-- columns: c: str | None (TEXT)
-- columns: d: int (BIGINT)
-- columns: e: str (TEXT)
-- columns: f: str (TEXT)
```

`mod` is one of the math functions, which return a real; `%` keeps integers.
`total` is `0.0` over no rows, where `sum` is `NULL`.

```sql
SELECT abs(id) AS a, round(ratio) AS b, round(id) AS c, random() AS d, sqrt(id) AS e, floor(ratio) AS f, total(ratio) AS g, mod(id, 2) AS h, id % 2 AS i FROM events
-- columns: a: int (INT)
-- columns: b: float (DOUBLE)
-- columns: c: float (DOUBLE)
-- columns: d: int (BIGINT)
-- columns: e: float | None (DOUBLE)
-- columns: f: float (DOUBLE)
-- columns: g: float (DOUBLE)
-- columns: h: float (DOUBLE)
-- columns: i: int (INT)
```

The hyperbolic functions return a real, and `NULL` outside their domain, as `acosh`
below 1 does.

```sql
SELECT sinh(ratio) AS a, cosh(ratio) AS b, tanh(ratio) AS c, asinh(ratio) AS d, acosh(ratio) AS e, atanh(ratio) AS f, ceil(1) AS g FROM events
-- columns: a: float (DOUBLE)
-- columns: b: float (DOUBLE)
-- columns: c: float (DOUBLE)
-- columns: d: float (DOUBLE)
-- columns: e: float | None (DOUBLE)
-- columns: f: float | None (DOUBLE)
-- columns: g: int (INT)
```

The JSON functions return text.

```sql
SELECT json_object('id', id) AS a, json_array(id, name) AS b, json_array_length('[1]') AS c, json_valid(name) AS d FROM events
-- columns: a: str (TEXT)
-- columns: b: str (TEXT)
-- columns: c: int (BIGINT)
-- columns: d: int (BIGINT)

-- `json_pretty` (SQLite 3.46) indents JSON text and raises an error on text that is not JSON
SELECT json_pretty(name) AS a, json_pretty(note, '  ') AS b FROM events
-- columns: a: str (TEXT)
-- columns: b: str | None (TEXT)
```

`->` gives the element as JSON text. `->>` and `json_extract` give its SQL value,
an integer, a real or text, so its type is not known.

```sql
SELECT note -> '$.a' AS a, note ->> '$.a' AS b, json_extract(note, '$.a') AS c FROM events
-- columns: a: str | None (TEXT)
-- columns: b: typing.Any (None)
-- columns: c: typing.Any (None)

-- `json_group_array` and `json_group_object` are an empty array or object over no rows.
SELECT json_group_array(id) AS a, json_group_object(name, note) AS b FROM events WHERE id < 0
-- columns: a: str (TEXT)
-- columns: b: str (TEXT)

-- `jsonb` stores JSON as a blob; `json_error_position` is where the text stops being JSON.
SELECT jsonb(note) AS a, json_error_position(note) AS b FROM events
-- columns: a: bytes | None (BLOB)
-- columns: b: int | None (BIGINT)
```

Each `jsonb_` function works as its `json_` one, but returns JSONB, a blob.
`jsonb_extract` returns a scalar element as its SQL value.

```sql
SELECT jsonb_array(id, note) AS a, jsonb_object('n', note) AS b, jsonb_set(note, '$.a', 1) AS c, jsonb_insert(note, '$.a', 1) AS d, jsonb_replace(note, '$.a', 1) AS e, jsonb_remove(note, '$.a') AS f, jsonb_patch(note, '{}') AS g, jsonb_array_insert(note, '$[0]', 1) AS h, json_array_insert(note, '$[0]', 1) AS i, jsonb_extract(note, '$.a') AS k, jsonb_group_array(id) AS l, jsonb_group_object(name, note) AS m FROM events
-- columns: a: bytes (BLOB)
-- columns: b: bytes (BLOB)
-- columns: c: bytes | None (BLOB)
-- columns: d: bytes | None (BLOB)
-- columns: e: bytes | None (BLOB)
-- columns: f: bytes | None (BLOB)
-- columns: g: bytes | None (BLOB)
-- columns: h: bytes | None (BLOB)
-- columns: i: str | None (TEXT)
-- columns: k: typing.Any (None)
-- columns: l: bytes (BLOB)
-- columns: m: bytes (BLOB)
-- rules: a: sqlite.json.blob-non-null / sqlite.json.blob-non-null
-- rules: b: sqlite.json.blob-non-null / sqlite.json.blob-non-null
-- rules: c: sqlite.json.blob-document / sqlite.json.blob-document
-- rules: d: sqlite.json.blob-document / sqlite.json.blob-document
-- rules: e: sqlite.json.blob-document / sqlite.json.blob-document
-- rules: f: sqlite.json.path-blob / sqlite.json.path-blob
-- rules: g: sqlite.json.blob / sqlite.json.blob
-- rules: h: sqlite.json.blob-document / sqlite.json.blob-document
-- rules: i: sqlite.json.document / sqlite.json.document
-- rules: k: sqlite.json.jsonb-extract / sqlite.json.jsonb-extract
-- rules: l: sqlite.json.aggregate-blob / sqlite.json.aggregate-blob
-- rules: m: sqlite.json.aggregate-blob / sqlite.json.aggregate-blob
```

The [percentile extension](https://www.sqlite.org/percentile.html) adds `median`,
`percentile`, `percentile_cont` and `percentile_disc`. Each returns a real, and `NULL`
when every input is `NULL`, even within a group.

```sql
SELECT median(ratio) AS a, percentile(id, 90) AS b, percentile_cont(ratio, 0.5) AS c, percentile_disc(id, 0.5) AS d FROM events GROUP BY name
-- columns: a: float | None (DOUBLE)
-- columns: b: float | None (DOUBLE)
-- columns: c: float | None (DOUBLE)
-- columns: d: float | None (DOUBLE)
-- rules: a: sqlite.aggregate.percentile / sqlite.aggregate.percentile
-- rules: b: sqlite.aggregate.percentile / sqlite.aggregate.percentile
-- rules: c: sqlite.aggregate.percentile / sqlite.aggregate.percentile
-- rules: d: sqlite.aggregate.percentile / sqlite.aggregate.percentile

-- Window functions and NULLIF
SELECT lag(id) OVER (ORDER BY id) AS a, lead(name, 1, 'x') OVER (ORDER BY id) AS b, first_value(ratio) OVER (ORDER BY id) AS c, nth_value(name, 2) OVER (ORDER BY id) AS d, percent_rank() OVER (ORDER BY id) AS e, cume_dist() OVER (ORDER BY id) AS f, nullif(name, 'x') AS g FROM events
-- columns: a: int | None (INT)
-- columns: b: str (TEXT)
-- columns: c: float (FLOAT)
-- columns: d: str | None (TEXT)
-- columns: e: float (DOUBLE)
-- columns: f: float (DOUBLE)
-- columns: g: str | None (TEXT)
```

`unhex` is `NULL` for text that is not hexadecimal. `likely` and `likelihood`
pass their argument through, and the `glob` and `like` functions are 0 or 1.

```sql
SELECT zeroblob(4) AS a, randomblob(4) AS b, unhex(name) AS c, sqlite_version() AS d, likely(id > 1) AS e, likelihood(name, 0.5) AS f, glob('a*', name) AS g, like('a%', name) AS h FROM events
-- columns: a: bytes (BLOB)
-- columns: b: bytes (BLOB)
-- columns: c: bytes | None (BLOB)
-- columns: d: str (TEXT)
-- columns: e: int (BOOLEAN)
-- columns: f: str (TEXT)
-- columns: g: int (BIGINT)
-- columns: h: int (BIGINT)
```

`unistr` reads backslash escapes, and `unistr_quote` quotes any value, `NULL`
included. `sqlite_compileoption_get(N)` is `NULL` past the last option.

```sql
SELECT unistr(note) AS a, unistr_quote(note) AS b, sqlite_compileoption_get(id) AS c, sqlite_compileoption_used(name) AS d FROM events
-- columns: a: str | None (TEXT)
-- columns: b: str (TEXT)
-- columns: c: str | None (TEXT)
-- columns: d: int (BIGINT)

-- A blob literal is a blob.
SELECT X'41' AS a FROM events
-- columns: a: bytes (VARBINARY)

-- `0x1F` is an integer, 64 bits in two's complement, as are digits grouped with `_`.
SELECT 0x1F AS a, -0x10 AS b, 0x8000000000000000 AS c, 1_000 AS d FROM events
-- columns: a: int (INT)
-- columns: b: int (INT)
-- columns: c: int (BIGINT)
-- columns: d: int (INT)

-- The `0x` prefix is case-insensitive.
SELECT 0X1F AS a, -0XFF AS b FROM events
-- columns: a: int (INT)
-- columns: b: int (INT)
```

## Blob substrings

`substr` of a blob is a blob; `trim` always returns text.

`schema.sql`:

```sql
CREATE TABLE files (id INTEGER PRIMARY KEY, data BLOB NOT NULL);
```

```sql
SELECT substr(data, 1, 2) AS a, trim(data) AS b FROM files
-- columns: a: bytes (VARBINARY)
-- columns: b: str (TEXT)
```

## Bitwise operators and accepted syntax

`&`, `|` and `~` convert their operands to 64-bit integers.

```sql
SELECT id & 3 AS a, id | 4 AS b, ~id AS c, name & 1 AS d, note | 1 AS e FROM events
-- columns: a: int (BIGINT)
-- columns: b: int (BIGINT)
-- columns: c: int (BIGINT)
-- columns: d: int (BIGINT)
-- columns: e: int | None (BIGINT)

-- So do the shifts `<<` and `>>`.
SELECT id << 2 AS a, note >> 1 AS b, id << 1 | 1 AS c FROM events
-- columns: a: int (BIGINT)
-- columns: b: int | None (BIGINT)
-- columns: c: int (BIGINT)
-- rules: a: sqlite.bitwise / sqlite.bitwise
-- rules: b: sqlite.bitwise / sqlite.bitwise
-- rules: c: sqlite.bitwise / sqlite.bitwise
```

SQLite gives an expression no type: a `CASE` returns whichever branch's value
runs, so branches of different types give their union. Numbers widen.
`ceil` returns an integer argument as it is.

```sql
SELECT CASE WHEN id > 1 THEN id ELSE name END AS a, coalesce(note, ratio) AS b, iif(id > 1, id, ratio) AS c, max(name, id) AS d, ceil(id) AS e FROM events
-- columns: a: int | str (None)
-- columns: b: str | float (None)
-- columns: c: float (FLOAT)
-- columns: d: str | int (None)
-- columns: e: int (INT)

SELECT id AS a FROM events UNION ALL SELECT name FROM events
-- columns: a: int | str (None)
```

SQLite reads a subquery in `FROM` without an alias; its columns are referenced
unqualified.

```sql
SELECT n, upper FROM (SELECT id AS n, upper(name) AS upper FROM events)
-- columns: n: int (INT)
-- columns: upper: str (TEXT)

-- `INDEXED BY` and `NOT INDEXED` only pick the index a query uses
SELECT e.id FROM events AS e INDEXED BY events_name JOIN events AS f NOT INDEXED ON e.id = f.id
-- columns: id: int (INT)
```

SQLite's `a IS b` compares any two values, `NULL` included: it is
`a IS NOT DISTINCT FROM b`, and `a IS NOT b` is `a IS DISTINCT FROM b`. Both are
never `NULL`.

```sql
SELECT note IS name AS a, note IS NOT 'x' AS b, note IS NULL AS c FROM events
-- columns: a: int (BOOLEAN)
-- columns: b: int (BOOLEAN)
-- columns: c: int (BOOLEAN)

-- `x ISNULL` is `x IS NULL`, and `x NOTNULL` is `x IS NOT NULL`.
SELECT note ISNULL AS a, note NOTNULL AS b FROM events WHERE name ISNULL
-- columns: a: int (BOOLEAN)
-- columns: b: int (BOOLEAN)
```

A frame that excludes the current row may be empty, so `sum` over it is `NULL`
for a row with no neighbours.

```sql
SELECT sum(id) OVER (ORDER BY id ROWS BETWEEN 1 PRECEDING AND 1 FOLLOWING EXCLUDE CURRENT ROW) AS a FROM events
-- columns: a: int | None (INT)
```

## PostgreSQL's JSON functions are unknown

SQLite has `json_group_array` and `json_object`, not `json_agg` or `json_build_object`:
it rejects them with `no such function: json_agg`.

```python
from sqlty import SQL

# error: [unknown-function] "function `json_agg` is not known to sqlty, so its result is untyped"
a = SQL("--sql\nSELECT json_agg(ratio) AS x FROM events")
# error: [unknown-function] "function `jsonb_object_agg` is not known to sqlty, so its result is untyped"
b = SQL("--sql\nSELECT jsonb_object_agg(name, ratio) AS x FROM events")
# error: [unknown-function] "function `to_json` is not known to sqlty, so its result is untyped"
c = SQL("--sql\nSELECT to_json(name) AS x FROM events")
```
