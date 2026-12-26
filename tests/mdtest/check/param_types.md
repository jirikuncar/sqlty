# Check arguments passed to query parameters

A marked helper's `params` argument, `*args` or `**params` carries the values of
the query's placeholders. Each argument whose type the source states is checked
against the type the query gives its parameter. An argument of unknown type is
never reported.

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    age INTEGER,
    born DATE,
    uid UUID NOT NULL DEFAULT gen_random_uuid()
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Arguments of params, `*args` and `**params`

Text is accepted for any type: the server coerces it, so a `str` is never a mismatch.
Numbers are interchangeable. PostgreSQL has no implicit cast between `boolean` and
the number types, and the drivers send `True` as a `boolean`, so `age = %s` with
`True` fails on the server. An explicit cast takes any argument: the server converts
the value, so only `None` for a `NOT NULL` target is reported.

`None` for a `NOT NULL` column is reported, but a comparison does not say whether
`None` is valid, so it is not. `= ANY(%s)` takes a list. A dict literal, or `**params`
keywords, binds `%(name)s` placeholders, and `*args` binds `$1`. Arguments of unknown
type are skipped, and a call without the params is not checked.

```python
from datetime import date, datetime
from decimal import Decimal
from typing import Annotated, LiteralString
from uuid import UUID
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], params: tuple[object, ...], form: type[T], /) -> list[T]: ...

ok = fetch_all("SELECT id FROM users WHERE id = %s AND name = %s", (1, "a"), int)
# error: [param-type-mismatch] "parameter 1 expects int, got bytes"
bad = fetch_all("SELECT id FROM users WHERE id = %s", (b"1",), int)
# error: [param-type-mismatch] "parameter 2 expects int, got bytes"
bytes_ = fetch_all("SELECT id FROM users WHERE name = %s AND age = %s", ["a", b"1"], int)
ok_negative = fetch_all("SELECT id FROM users WHERE id = %s", (-1,), int)
negative_float = fetch_all("SELECT id FROM users WHERE id = %s", (-b"1",), int)

text = fetch_all("SELECT id FROM users WHERE id = %s AND born = %s", ("1", "2020-01-01"), int)

numbers = fetch_all("SELECT id FROM users WHERE id = %s AND age > %s", (1.5, Decimal("2")), int)
ok_limit = fetch_all("SELECT id FROM users LIMIT %s", (2.0,), int)

# error: [param-type-mismatch] "parameter 1 expects int, got bool"
age = fetch_all("SELECT id FROM users WHERE age = %s", (True,), int)
# error: [param-type-mismatch] "parameter 1 expects bool, got int"
flag = fetch_all("SELECT id FROM users WHERE (age > 1) = %s", (1,), int)
ok_flag = fetch_all("SELECT id FROM users WHERE (age > 1) = %s", (False,), int)
# error: [param-type-mismatch] "parameter 1 expects bool, got int"
condition = fetch_all("SELECT id FROM users WHERE %s", (1,), int)
ok_condition = fetch_all("SELECT id FROM users WHERE %s AND age > %s", (True, 1), int)

# error: [column-count-mismatch] "str takes 1 column but query returns 3 columns"
cast = fetch_all("SELECT %s::text, CAST(%s AS int), %s::text[]", (1, date(2020, 1, 1), (1, 2)), str)

compatible = fetch_all("SELECT id FROM users WHERE id = %s AND born = %s", (1, datetime.now()), int)
# error: [param-type-mismatch] "parameter 2 expects datetime.date, got decimal.Decimal"
decimal_date = fetch_all("SELECT id FROM users WHERE id = %s AND born = %s", (1, Decimal("1")), int)

# Other helper shapes.
def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...]) -> None: ...
def execute_default(query: Annotated[LiteralString, SQL], params: tuple[object, ...] = ()) -> None: ...
def execute_named(query: Annotated[LiteralString, SQL], params: dict[str, object], /) -> None: ...
def run(query: Annotated[LiteralString, SQL], /, **params: object) -> None: ...
async def fetch(query: Annotated[LiteralString, SQL], *args: object, timeout: float | None = None) -> list[object]: ...

execute("INSERT INTO users (id, name, age) VALUES (%s, %s, %s)", (1, "a", None))
# error: [param-type-mismatch] "parameter 2 is not nullable, got None"
execute("INSERT INTO users (id, name, age) VALUES (%s, %s, %s)", (1, None, 3))
execute("DELETE FROM users WHERE age = %s", (None,))

def lookup(uid: UUID, born: date, age: bytes, other):
    execute("DELETE FROM users WHERE uid = %s AND born = %s", (uid, born))
    execute("DELETE FROM users WHERE uid = %s", (other,))
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    execute("DELETE FROM users WHERE age = %s", (age,))
    # error: [param-type-mismatch] "parameter 1 expects uuid.UUID, got datetime.date"
    execute("DELETE FROM users WHERE uid = %s", (born,))

ids: list[int] = [1, 2]
execute("DELETE FROM users WHERE id = ANY(%s)", ([1, 2],))
execute("DELETE FROM users WHERE id = ANY(%s)", (ids,))
# error: [param-type-mismatch] "parameter 1 expects list[int], got int"
execute("DELETE FROM users WHERE id = ANY(%s)", (1,))
# error: [param-type-mismatch] "parameter 1 expects list[int], got list[bytes]"
execute("DELETE FROM users WHERE id = ANY(%s)", ([b"1"],))

execute_named("DELETE FROM users WHERE id = %(id)s", {"id": 1})
# error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
execute_named("DELETE FROM users WHERE id = %(id)s", {"id": b"1"})
run("DELETE FROM users WHERE id = %(id)s AND name = %(name)s", id=1, name="a")
# error: [param-type-mismatch] "parameter 'id' expects int, got bytes"
run("DELETE FROM users WHERE id = %(id)s", id=b"1")

async def main() -> None:
    await fetch("SELECT id FROM users WHERE id = $1 AND name = $2", 1, "a", timeout=3)
    # error: [param-type-mismatch] "parameter 2 expects str, got int"
    await fetch("SELECT id FROM users WHERE id = $1 AND name = $2", 1, 2, timeout=3)

def f(x, y: "list[int]", *rest):
    execute("DELETE FROM users WHERE id = %s AND age = %s", (x, y))
    execute("DELETE FROM users WHERE id = %s AND age = %s", (*rest,))
    execute("DELETE FROM users WHERE id = %s", tuple(rest))

execute_default("DELETE FROM users WHERE id = %s")
```

### A name bound again

A comprehension or a `lambda` that binds a name hides its type and value, and so the class
of the object a helper method is called on. Outside, and in the first iterable, the name keeps both. A
text a nested function replaces through `nonlocal` is no longer known.

```python
from typing import Annotated, LiteralString

from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...], /) -> list[int]: ...

def typed(v: bytes, ids: list[int]) -> None:
    [execute("DELETE FROM users WHERE id = %s", (v,)) for v in ids]
    (lambda v: execute("DELETE FROM users WHERE id = %s", (v,)))(1)
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    [v for v in execute("DELETE FROM users WHERE id = %s", (v,))]
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    execute("DELETE FROM users WHERE id = %s", (v,))

def called(ids: list[int]) -> None:
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    [execute("DELETE FROM users WHERE id = %s", (bytes(v),)) for v in ids]
    [execute("DELETE FROM users WHERE id = %s", (bytes(1),)) for bytes in [int]]

def texts() -> None:
    v = "abc"
    (lambda v: execute("DELETE FROM users WHERE id = %s", (v,)))("1")
    # error: [param-type-mismatch] "parameter 1 is 'abc', which is not valid input for integer"
    execute("DELETE FROM users WHERE id = %s", (v,))

def replaced() -> None:
    v = "abc"
    def fix() -> None:
        nonlocal v
        v = "1"
    fix()
    execute("DELETE FROM users WHERE id = %s", (v,))

class Db:
    def run(self, query: Annotated[LiteralString, SQL], params: tuple[object, ...], /) -> list[int]: ...

    @staticmethod
    def once(query: Annotated[LiteralString, SQL], params: tuple[object, ...], /) -> list[int]: ...

def extended() -> None:
    v = "abc"
    def more() -> None:
        nonlocal v
        v += "1"
    more()
    execute("DELETE FROM users WHERE id = %s", (v,))

def receivers(db: Db, others: list[object]) -> None:
    [db.run("DELETE FROM users WHERE id = %s", (b"1",)) for db in others]
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    [db.run("DELETE FROM users WHERE id = %s", (b"1",)) for _ in others]
    [Db.once("DELETE FROM users WHERE id = %s", (b"1",)) for Db in others]
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    Db.once("DELETE FROM users WHERE id = %s", (b"1",))

def lazy() -> None:
    db = None
    def connect() -> None:
        nonlocal db
        db = Db()
        # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
        db.run("DELETE FROM users WHERE id = %s", (b"1",))
    connect()

def reconnected(db: Db, connect: type[object]) -> None:
    def reconnect() -> None:
        nonlocal db
        db = connect()
    reconnect()
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    db.run("DELETE FROM users WHERE id = %s", (b"1",))
```

The same holds for a name a function declares `global`, and a class body calls methods on the
object it binds.

```python
from typing import Annotated, LiteralString

from sqlty import SQL

class Db:
    def run(self, query: Annotated[LiteralString, SQL], params: tuple[object, ...], /) -> list[int]: ...

db: Db = Db()
lazy = None
v = "abc"

def connect(lazy: list[object]) -> None:
    def nested() -> None:
        global lazy
        lazy = Db()
        # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
        lazy.run("DELETE FROM users WHERE id = %s", (b"1",))

def close() -> None:
    global db, v
    db = None
    v = "1"

def read(db: list[object]) -> None:
    def nested() -> None:
        global db
        # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
        db.run("DELETE FROM users WHERE id = %s", (b"1",))
        db.run("DELETE FROM users WHERE id = %s", (v,))
    db.run("DELETE FROM users WHERE id = %s", (b"1",))
    lazy.run("DELETE FROM users WHERE id = %s", (b"1",))

class Holder:
    held = Db()
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    rows = held.run("DELETE FROM users WHERE id = %s", (b"1",))
    rest = [held.run("DELETE FROM users WHERE id = %s", (b"1",)) for _ in range(2)]

class Same:
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    db = db.run("DELETE FROM users WHERE id = %s", (b"1",))

def owned(lazy: Db) -> None:
    class Holder:
        nonlocal lazy
        # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
        rows = lazy.run("DELETE FROM users WHERE id = %s", (b"1",))
        lazy = None

def replaced(first: Db, other: Db) -> None:
    db = first
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    db.run("DELETE FROM users WHERE id = %s", (b"1",))
    kept = other
    def drop() -> None:
        nonlocal kept
        kept = other
        kept.run("DELETE FROM users WHERE id = %s", (b"1",))
    other = object()

looped = db
for looped in [object()]:
    pass
looped.run("DELETE FROM users WHERE id = %s", (b"1",))

def own_class(value: Db) -> None:
    def setter(value: Db) -> None:
        global held
        held = value
    from other import Db
    held.run("DELETE FROM users WHERE id = %s", (b"1",))
```

#### The class of a composite

`schema.sql`:

```sql
CREATE TYPE address AS (street text);
CREATE TABLE homes (id INTEGER PRIMARY KEY, addr address);
```

```python
from typing import Annotated, LiteralString, NamedTuple

from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...], /) -> list[int]: ...

class Bad(NamedTuple):
    street: int

class Good(NamedTuple):
    street: str

def composites(kinds: list[type[object]]) -> None:
    [execute("UPDATE homes SET addr = %s WHERE id = 1", (Bad(1),)) for Bad in kinds]
    # error: [param-type-mismatch] "Bad.street is int but composite address field 'street' expects str"
    [execute("UPDATE homes SET addr = %s WHERE id = 1", (Bad(1),)) for _ in kinds]

def replaced_class() -> None:
    addr = Bad(1)
    kept = Bad(1)
    def fix() -> None:
        nonlocal addr
        addr = Good("x")
        execute("UPDATE homes SET addr = %s WHERE id = 1", (addr,))
    fix()
    execute("UPDATE homes SET addr = %s WHERE id = 1", (addr,))
    # error: [param-type-mismatch] "Bad.street is int but composite address field 'street' expects str"
    execute("UPDATE homes SET addr = %s WHERE id = 1", (kept,))
```

### MySQL and SQLite take either

They read `TRUE` as `1`.

```toml
[tool.sqlty]
dialect = "mysql"
```

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], params: tuple[object, ...], form: type[T], /) -> list[T]: ...

# error:
age = fetch_all("SELECT id FROM users WHERE age = %s", (True,), int)
```
