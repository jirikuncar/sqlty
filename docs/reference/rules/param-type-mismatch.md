---
order: 430
group: "params"
severity: "error"
fixable: false
summary: "Call passes an argument the query's parameter can't take"
origin: "Python"
---

# param-type-mismatch

Default severity: **error**

## What it does

Checks the arguments a call passes for its query's placeholders against the
type each placeholder takes from its context: the column it is compared with
or stored in, a cast, `LIMIT`, an `IN` list, `= ANY(%s)` (a list), a condition
(`WHERE %s`, `%s AND ...`, `CASE WHEN %s`: a `bool` in PostgreSQL). It applies
to calls of a [marked helper](../../guide/helpers.md) whose parameters are spelled
out: a `params` argument holding a tuple, list or dict literal, `*args`, or
`**params`.

Driver calls are checked too: `execute` and `executemany` (each row) on a
psycopg, sqlite3, aiosqlite or rustmy connection or cursor, `execute_fetchall` and
`execute_insert` on an aiosqlite connection, and `execute`, `fetch`,
`fetchrow`, `fetchval`, `executemany` and `fetchmany` (each row) on an asyncpg
connection, when the file binds the receiver to `psycopg.connect(...)`,
`sqlite3.connect(...)`, `aiosqlite.connect(...)`, `asyncpg.connect(...)`,
`rustmy.connect(...)`, `rustmy.aio.connect(...)`, `rustmy.Pool(...)`,
`rustmy.aio.create_pool(...)`, `<connection>.cursor()`, `<pool>.acquire()` or a
driver class annotation, the `execute` and
`scalar` helpers of `sqlty.drivers.psycopg`, a Django cursor and `Model.objects.raw`, and
SQLAlchemy's `execute`, `scalar`, `scalars`, `stream` and `stream_scalars` of `text(query)`, with its parameters when they are a dict literal. The query is read as a helper's is, each
variant of one built in branches on its own. A single value passed
as a driver call's parameters, `execute(query, user_id)`, is reported too: the
driver raises `TypeError` and wants a sequence, `(user_id,)`. sqlite3 (and so
aiosqlite) reads a `str` or `bytes` as a sequence, so those are left alone there,
and rustmy binds a single value to the query's one placeholder. psycopg and rustmy
bind `%s` from a sequence and `%(name)s` from a mapping only, and reject a query
with both: a mapping for `%s`, a sequence for `%(name)s` or a mixed query is
reported.

A value for a PostgreSQL composite parameter is compared with the composite's fields:
a tuple literal, which psycopg sends as a record, by its item count and item types, and
an instance of a row class (`NamedTuple`, dataclass, `TypedDict`, Pydantic model) or a
list literal of them by the class's fields, as
[`params-type-mismatch`](params-type-mismatch.md) compares a class in `P`.

The fields of a `--sql` t-string are checked as well: psycopg sends each
`{value}` as a parameter. A t-string with a field that changes the SQL, such as
`{part:q}`, is not.

An argument is judged only where the source states its type: a literal, a
variable bound to a literal, annotated or assigned a class, a constant imported
from a checked module, a call of a known class (`date(...)`, `UUID(...)`). An argument of unknown type is never reported. A `str` is
text the server reads as the parameter's type, so on PostgreSQL a `str` literal, or a name
bound once to one, is checked as the server reads it: text an integer, `numeric`, `real`,
`double precision`, `boolean`, `uuid`, date, time or `interval` parameter rejects, such as
`"abc"` for an integer, text that is no JSON for a `json` or `jsonb` parameter
(`"{not json"`, `'{"a": NaN}'`), text that is no array literal for an array one (`"[1,2]"`,
where PostgreSQL reads `"{1,2}"`), and a value outside an enum or `CHECK (col IN (...))`.
The items of an array literal are not read, nor is JSON text passed to asyncpg, which a
codec set with `set_type_codec` may encode. A member of
a `str` enum the module defines is checked as its value, and a name annotated with the
class as each of its members' values. Date, time
and interval text is reported only when it holds no value at all (`"not a date"`) or is an
ISO date or time out of range (`"2026-02-30"`). Any other `str` is accepted, as are those
of MySQL and SQLite. `int`, `float` and `Decimal` are
interchangeable. On PostgreSQL a `bool` is not a number and an `int` is not a
`boolean`, since the server has no implicit cast between them; MySQL takes
either. asyncpg encodes each argument as its parameter's type: it takes a
`bool` for a number, but not a `str` for a number, a date or time, `bytes` or a list. A parameter with an explicit cast (`%s::text`) takes
anything. The other operand of an operator says what an untyped value would be, but psycopg
sends a `date` as a date, so `day > %s - 7` takes one as well as an `int`. `None` is reported only for a parameter stored in a `NOT NULL`
column. SQLite is dynamically typed: with `dialect = "sqlite"` only `None` is
checked.

The ESLint plugin checks the values interpolated into a query template, with type
information: see [TypeScript and JavaScript](../../recipes/eslint.md#values-the-parameter-cannot-take).

## Why is this bad?

The database rejects the value, or compares it in a way that never matches,
at run time and only on the path that runs the query.

## Example

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, born DATE);
```

```python
from datetime import date
from typing import Annotated, LiteralString

from sqlty import SQL


def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...]) -> None: ...


execute("SELECT name FROM users WHERE id = %s AND born > %s", (1, date(2000, 1, 1)))
# error: [param-type-mismatch] "parameter 1 expects int, got datetime.date"
execute("SELECT name FROM users WHERE id = %s", (date(2000, 1, 1),))
# error: [param-type-mismatch] "parameter 2 is not nullable, got None"
execute("INSERT INTO users (id, name) VALUES (%s, %s)", (1, None))
# error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
execute("DELETE FROM users WHERE id = %(id)s", {"id": b"1"})
# error: [param-type-mismatch] "parameter 1 expects int, got bytes"
execute("SELECT name FROM users LIMIT %s", (b"1",))
# error: [param-type-mismatch] "parameter 1 is 'abc', which is not valid input for integer"
execute("SELECT name FROM users WHERE id = %s", ("abc",))
```

## Fix

Pass a value of the type the query expects, or change the query.
Turn the rule off with `param-type-mismatch = "ignore"` in
`[tool.sqlty.rules]`.
