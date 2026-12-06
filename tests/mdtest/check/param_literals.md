# Parameters compared with Literal columns

A column with a value set (a `CHECK ... IN`, an enum, a constant) gives its parameters the
type `str` or `int`, not a `Literal`: the check cannot know which value a caller passes,
and a `str` is accepted unless it is a literal outside the set.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN ('pending', 'paid')),
    priority INTEGER NOT NULL CHECK (priority IN (1, 2, 3))
);
```

## Inferred type

```sql
SELECT id FROM orders WHERE status = %s AND priority = %s AND status = ANY(%s)
-- params: 1: str (TEXT)
-- params: 2: int (INT)
-- params: 3: list[str] (ARRAY<TEXT>)
```

## Arguments checked against a column's values

An arbitrary `str` argument is accepted. A complex number, a list of only `None` and
a dict with a key that is not a string give nothing to compare; a negated `bool` is
an `int` and a set is a list.

`P` of `SQL[R, P]` that annotates a parameter `Literal[...]` with a value its column never
holds is reported: the database rejects the write, or the comparison matches no row. A
`Literal` that keeps one value of the column, and a `str`, are accepted. A parameter
also compared with a constant, or by another operator than `=` and `IN`, may hold
other values: it is not judged.

```python
from typing import Annotated, Any, Literal, LiteralString, TypedDict
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], params: tuple[object, ...], form: type[T], /) -> list[T]: ...

def fetch_any[T](query: Annotated[LiteralString, SQL], params: Any, form: type[T], /) -> list[T]: ...

def by_status(status: str, priority: int) -> list[int]:
    return fetch_all("SELECT id FROM orders WHERE status = %s AND priority = %s", (status, priority), int)

known = fetch_all("SELECT id FROM orders WHERE status = %s", ("paid",), int)
# error: [param-type-mismatch] "parameter 1 is 'unknown', not one of 'paid', 'pending'"
unlisted = fetch_all("SELECT id FROM orders WHERE status = %s", ("unknown",), int)
# error: [param-type-mismatch] "parameter 1 expects str, got bytes"
wrong = fetch_all("SELECT id FROM orders WHERE status = %s", (b"paid",), int)

a = fetch_any("SELECT id FROM orders WHERE priority = %s", (1j,), int)
b = fetch_any("SELECT id FROM orders WHERE priority = %s", (-1j,), int)
c = fetch_any("SELECT id FROM orders WHERE priority = %s", (-True,), int)
d = fetch_any("SELECT id FROM orders WHERE priority = ANY(%s)", ({1, 2},), int)
e = fetch_any("SELECT id FROM orders WHERE priority = ANY(%s)", ([None],), int)
f = fetch_any("SELECT id FROM orders WHERE priority = %(p)s", {1: 2}, int)

class Refund(TypedDict):
    status: Literal["paid", "refunded"]

# error: [params-type-mismatch] "tuple[Literal['refunded'], int] item 1 is Literal['refunded'] but query parameter 1 is never 'refunded'"
lit_a = SQL[tuple[int], tuple[Literal["refunded"], int]]("--sql\nSELECT id FROM orders WHERE status = %s AND priority = %s")
# error: [params-type-mismatch] "tuple[str, Literal[3, 4] | None] item 2 is Literal[3, 4] | None but query parameter 2 is never 4"
# error: [params-type-mismatch] "tuple[str, Literal[3, 4] | None] item 2 is Literal[3, 4] | None but query parameter 2 is not nullable"
lit_b = SQL[tuple[()], tuple[str, Literal[3, 4] | None]]("--sql\nUPDATE orders SET status = %s, priority = %s WHERE id = 1")
# error: [params-type-mismatch] "Refund.status is Literal['paid', 'refunded'] but query parameter 'status' is never 'refunded'"
lit_c = SQL[tuple[int], Refund]("--sql\nSELECT id FROM orders WHERE status = %(status)s")
lit_d = SQL[tuple[int], tuple[Literal["paid", "pending"], Literal[1] | None, str]]("--sql\nSELECT id FROM orders WHERE status = %s AND priority = %s AND status = %s")

class Filter(TypedDict):
    f: Literal["all", "paid"]

lit_e = SQL[tuple[int], Filter]("--sql\nSELECT id FROM orders WHERE (%(f)s = 'all' OR status = %(f)s)")
lit_f = SQL[tuple[int], tuple[Literal["m"]]]("--sql\nSELECT id FROM orders WHERE status > %s")
lit_g = SQL[tuple[int], tuple[Literal["x"]]]("--sql\nSELECT id FROM orders WHERE status <> %s")
lit_h = SQL[tuple[str], tuple[Literal["unknown"]]]("--sql\nSELECT COALESCE(status, %s) FROM orders")
```

### A TypedDict of another module

`pkg/models.py`:

```python
from typing import Literal, TypedDict


class Refund(TypedDict):
    status: Literal["paid", "refunded"]
```

```python
from sqlty import SQL
from pkg.models import Refund

# error: [params-type-mismatch] "Refund.status is Literal['paid', 'refunded'] but query parameter 'status' is never 'refunded'"
c = SQL[tuple[int], Refund]("--sql\nSELECT id FROM orders WHERE status = %(status)s")
```

### An enum

```toml
[tool.sqlty]
schema = "enum.sql"
```

`enum.sql`:

```sql
CREATE TYPE mood AS ENUM ('sad', 'ok');
CREATE TABLE people (id INTEGER PRIMARY KEY, current mood NOT NULL);
```

```python
from typing import Literal
from sqlty import SQL

# error: [params-type-mismatch] "tuple[Literal['happy']] item 1 is Literal['happy'] but query parameter 1 is never 'happy'"
a = SQL[tuple[int], tuple[Literal["happy"]]]("--sql\nSELECT id FROM people WHERE current = %s")
```

### Negative and hexadecimal integers

`Literal[-1]` and `Literal[0x10]` are the integers -1 and 16, in the annotation and in the
column's values alike.

```toml
[tool.sqlty]
schema = "signed.sql"
```

`signed.sql`:

```sql
CREATE TABLE moves (id INTEGER PRIMARY KEY, step INTEGER NOT NULL CHECK (step IN (-1, 16)));
```

```python
from typing import Literal
from sqlty import SQL

a = SQL[tuple[int], tuple[Literal[-1, 0x10]]]("--sql\nSELECT id FROM moves WHERE step = %s")
# error: [params-type-mismatch] "tuple[Literal[-2, 1]] item 1 is Literal[-2, 1] but query parameter 1 is never -2, 1"
b = SQL[tuple[int], tuple[Literal[-2, 1]]]("--sql\nSELECT id FROM moves WHERE step = %s")
# Not an integer literal, so not checked.
c = SQL[tuple[int], tuple[Literal[--1]]]("--sql\nSELECT id FROM moves WHERE step = %s")
```

### A CHAR(n) column

PostgreSQL drops the trailing spaces of a `CHAR(n)` value before it compares or stores it,
so `'paid '` is `'paid'`. Its parameters are judged against the `CHECK` values even when
they are shorter than `n`; the rows keep `str` there, as their values come back padded.

```toml
[tool.sqlty]
schema = "flags.sql"
```

`flags.sql`:

```sql
CREATE TABLE flags (id INTEGER PRIMARY KEY, flag CHAR(4) NOT NULL CHECK (flag IN ('paid', 'open', 'ab  ')));
CREATE TABLE payments (id INTEGER PRIMARY KEY, state CHAR(8) NOT NULL CHECK (state IN ('pending', 'paid')));
```

```python
from typing import Any, Annotated, Literal, LiteralString
from sqlty import SQL

def fetch_any[T](query: Annotated[LiteralString, SQL], params: Any, form: type[T], /) -> list[T]: ...

a = SQL[tuple[int], tuple[Literal["paid", "open  ", "ab"]]]("--sql\nSELECT id FROM flags WHERE flag = %s")
# error: [params-type-mismatch] "tuple[Literal['Paid', ' paid']] item 1 is Literal['Paid', ' paid'] but query parameter 1 is never ' paid', 'Paid'"
b = SQL[tuple[()], tuple[Literal["Paid", " paid"]]]("--sql\nUPDATE flags SET flag = %s WHERE id = 1")

c = fetch_any("SELECT id FROM flags WHERE flag = %s", ("paid  ",), int)
e = fetch_any("SELECT id FROM flags WHERE flag = %s", ("ab",), int)
# error: [param-type-mismatch] "parameter 1 is ' paid', not one of 'ab  ', 'open', 'paid'"
d = fetch_any("SELECT id FROM flags WHERE flag = %s", (" paid",), int)

f = SQL[tuple[str], tuple[Literal["paid", "pending  "]]]("--sql\nSELECT state FROM payments WHERE state = %s")
# error: [params-type-mismatch] "tuple[Literal['open']] item 1 is Literal['open'] but query parameter 1 is never 'open'"
g = SQL[tuple[()], tuple[Literal["open"]]]("--sql\nINSERT INTO payments (id, state) VALUES (1, %s)")
h = fetch_any("SELECT id FROM payments WHERE state IN (%s, 'paid')", ("paid    ",), int)
# error: [param-type-mismatch] "parameter 1 is 'Paid', not one of 'paid', 'pending'"
i = fetch_any("SELECT id FROM payments WHERE state = %s", ("Paid",), int)
```

### A CHAR(n) column of an overridden type

A converter's type replaces the column's values, so its parameters are not judged.

```toml
[tool.sqlty]
schema = "codes.sql"

[tool.sqlty.types]
CHAR = "app.Code"
```

`codes.sql`:

```sql
CREATE TABLE codes (id INTEGER PRIMARY KEY, code CHAR(8) NOT NULL CHECK (code IN ('pending', 'paid')));
```

```python
from typing import Literal
from sqlty import SQL

a = SQL[tuple[int], tuple[Literal["open"]]]("--sql\nSELECT id FROM codes WHERE code = %s")
```

### SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "sqlite.sql"
```

`sqlite.sql`:

```sql
CREATE TABLE orders (id INTEGER PRIMARY KEY, status TEXT NOT NULL CHECK (status IN ('pending', 'paid')));
```

```python
from typing import Literal
from sqlty import SQL

# error: [params-type-mismatch] "tuple[Literal['refunded']] item 1 is Literal['refunded'] but query parameter 1 is never 'refunded'"
a = SQL[tuple[()], tuple[Literal["refunded"]]]("--sql\nUPDATE orders SET status = ? WHERE id = 1")
```

### MySQL is not judged

```toml
[tool.sqlty]
dialect = "mysql"
schema = "mysql.sql"
```

`mysql.sql`:

```sql
CREATE TABLE orders (id INT PRIMARY KEY, status ENUM('pending', 'paid') NOT NULL);
```

```python
from typing import Literal
from sqlty import SQL

# error:
a = SQL[tuple[int], tuple[Literal["PAID"]]]("-- sql\nSELECT id FROM orders WHERE status = %s")
```

## `str` enum arguments

An `enum.StrEnum` member, or a member of an `Enum` that also subclasses `str`, is sent as
its value, so it is checked like a literal of it. A variable typed with the class may be
any member: a member whose value the column rejects is reported. Members are read from
the class body of the module; an `auto()` or non-string value, an annotated member, a
`__new__`, a plain `Enum`, and a class of another module give nothing to compare.

```python
import enum
from enum import Enum, StrEnum

import psycopg
from sqlty import SQL
from sqlty.drivers.psycopg import execute


class Status(enum.StrEnum):
    """Order states."""

    PENDING = "pending"
    REFUNDED = "refunded"

    def label(self) -> str:
        return self.value


class Known(str, Enum):
    PENDING = "pending"
    PAID = "paid"
    LOST = "lost"


class Counted(StrEnum):
    PENDING = enum.auto()


class Named(Enum):
    REFUNDED = "refunded"


class Typed(StrEnum):
    _ignore_ = ["helper"]
    REFUNDED: str = "refunded"


class Empty(StrEnum):
    pass


class Shouted(StrEnum):
    PAID = "paid"

    def __new__(cls, value: str) -> "Shouted":
        member = str.__new__(cls, value.upper())
        member._value_ = value
        return member


by_status = SQL[tuple[int]]("--sql\nSELECT id FROM orders WHERE status = %s")


def find(conn: psycopg.Connection, status: Status, known: Known, counted: Counted, named: Named) -> None:
    # error: [param-type-mismatch] "parameter 1 is 'refunded', not one of 'paid', 'pending'"
    conn.execute(by_status, (Status.REFUNDED,))
    conn.execute(by_status, (Status.PENDING,))
    # error: [param-type-mismatch] "parameter 1 is 'refunded', not one of 'paid', 'pending'"
    conn.execute(by_status, (status,))
    conn.execute(by_status, (Known.PAID,))
    # error: [param-type-mismatch] "parameter 1 is 'lost', not one of 'paid', 'pending'"
    conn.execute(by_status, (Known.LOST,))
    conn.execute(by_status, (counted,))
    conn.execute(by_status, (named,))
    conn.execute(by_status, (Named.REFUNDED,))
    conn.execute(by_status, (Typed.REFUNDED,))
    conn.execute(by_status, (Empty.PENDING,))
    conn.execute(by_status, (Status.MISSING,))
    conn.execute(by_status, (Shouted.PAID,))
    # error: [param-type-mismatch] "parameter 1 is 'refunded', not one of 'paid', 'pending'"
    execute(conn, by_status, (Status.REFUNDED,))
```
