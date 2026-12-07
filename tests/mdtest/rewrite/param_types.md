# Parameter types

`rewrite` writes the type of the parameters of each query, `SQL[R, P]`: a `tuple` for
positional parameters, and a generated `TypedDict` for named ones.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL, email TEXT, born DATE);
```

## Positional parameters

A parameter is `T | None` unless a `NOT NULL` column stores it.

```python
q = "--sql\nSELECT name FROM users WHERE id = %s AND born > %s"
r = "--sql\nINSERT INTO users (id, name, email) VALUES (%s, %s, %s)"
# rewritten-file: import datetime
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[str], tuple[int | None, datetime.date | None]]("--sql\nSELECT name FROM users WHERE id = %s AND born > %s")
# rewritten-file: r = "--sql\nINSERT INTO users (id, name, email) VALUES (%s, %s, %s)"
```

## No parameters

A query without parameters keeps `SQL[R]`: `P` defaults to `Any`.

```python
q = "--sql\nSELECT name FROM users"
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[str]]("--sql\nSELECT name FROM users")
```


## A `tuple[()]` you wrote is kept

```python
from sqlty import SQL

q = SQL[tuple[str], tuple[()]]("--sql\nSELECT name FROM users")
count = SQL[tuple[int], tuple[()]]("--sql\nSELECT count(*) FROM users")
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file: q = SQL[tuple[str], tuple[()]]("--sql\nSELECT name FROM users")
# rewritten-file: count = SQL[tuple[int], tuple[()]]("--sql\nSELECT count(*) FROM users")
```

## Named parameters

```python
by_id = "--sql\nSELECT name FROM users WHERE id = %(id)s OR email = %(email)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByIdParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:     email: str | None
# rewritten-file:
# rewritten-file:
# rewritten-file: by_id = SQL[tuple[str], ByIdParams]("--sql\nSELECT name FROM users WHERE id = %(id)s OR email = %(email)s")
```

## A named parameter used more than once

It is one key, of the type its first typed use gives, a cast included.

```python
search = """--sql
SELECT id FROM users
WHERE (%(name)s::text IS NULL OR name = %(name)s)
  AND (NOT (%(young)s::boolean OR %(old)s::boolean) OR (%(young)s AND born > '2008-01-01') OR (%(old)s AND born < '1966-01-01'))
"""
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class SearchParams(typing.TypedDict):
# rewritten-file:     name: str | None
# rewritten-file:     young: bool | None
# rewritten-file:     old: bool | None
# rewritten-file:
# rewritten-file:
# rewritten-file: search = SQL[tuple[int], SearchParams]("""--sql
# rewritten-file: SELECT id FROM users
# rewritten-file: WHERE (%(name)s::text IS NULL OR name = %(name)s)
# rewritten-file:   AND (NOT (%(young)s::boolean OR %(old)s::boolean) OR (%(young)s AND born > '2008-01-01') OR (%(old)s AND born < '1966-01-01'))
# rewritten-file: """)
```

## A constant's class is named in Pascal case

```python
BY_EMAIL = "--sql\nSELECT id FROM users WHERE email = %(email)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByEmailParams(typing.TypedDict):
# rewritten-file:     email: str | None
# rewritten-file:
# rewritten-file:
# rewritten-file: BY_EMAIL = SQL[tuple[int], ByEmailParams]("--sql\nSELECT id FROM users WHERE email = %(email)s")
```

## Named parameters outside an assignment

```python
def run(query: str) -> None: ...


run("--sql\nSELECT name FROM users WHERE id = %(id)s")
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class QueryParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: def run(query: str) -> None: ...
# rewritten-file:
# rewritten-file:
# rewritten-file: run(SQL[tuple[str], QueryParams]("--sql\nSELECT name FROM users WHERE id = %(id)s"))
```

## A parenthesized query names its class

```python
q = (
    "--sql\nSELECT name FROM users WHERE id = %(id)s"
)
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class QParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: q = (
# rewritten-file:     SQL[tuple[str], QParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# rewritten-file: )
```

## Each named query gets its own class

```python
by_id = "--sql\nSELECT name FROM users WHERE id = %(id)s"
by_id_again = "--sql\nSELECT email FROM users WHERE id = %(id)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByIdParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByIdAgainParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: by_id = SQL[tuple[str], ByIdParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# rewritten-file: by_id_again = SQL[tuple[str | None], ByIdAgainParams]("--sql\nSELECT email FROM users WHERE id = %(id)s")
```

## A name already taken gets a number

```python
QParams = None
q = "--sql\nSELECT name FROM users WHERE id = %(id)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class QParams2(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: QParams = None
# rewritten-file: q = SQL[tuple[str], QParams2]("--sql\nSELECT name FROM users WHERE id = %(id)s")
```

## A class it generated before is reused

```python
import typing

from sqlty import SQL


# sqlty: generated
class QParams(typing.TypedDict):
    id: int | None


q = SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# rewritten-file: import typing
# rewritten-file:
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class QParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: q = SQL[tuple[str], QParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
```

## A keyword parameter takes the functional `TypedDict` syntax

```python
q = "--sql\nSELECT name FROM users WHERE id = %(from)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: QParams = typing.TypedDict('QParams', {'from': int | None})
# rewritten-file:
# rewritten-file:
# rewritten-file: q = SQL[tuple[str], QParams]("--sql\nSELECT name FROM users WHERE id = %(from)s")
```

## Python 3.15 closes them

When `requires-python` rules out Python 3.14, a generated class takes no other keys
([PEP 728](https://peps.python.org/pep-0728/)), so a typo in a key is a type error.

```toml
[project]
requires-python = ">=3.15"
```

```python
by_id = "--sql\nSELECT name FROM users WHERE id = %(id)s"
q = "--sql\nSELECT name FROM users WHERE id = %(from)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByIdParams(typing.TypedDict, closed=True):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: QParams = typing.TypedDict('QParams', {'from': int | None}, closed=True)
# rewritten-file:
# rewritten-file:
# rewritten-file: by_id = SQL[tuple[str], ByIdParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# rewritten-file: q = SQL[tuple[str], QParams]("--sql\nSELECT name FROM users WHERE id = %(from)s")
```

## `python-version` closes them too

`python-version` wins over `requires-python`, so a project can target 3.15 before it drops
3.14.

```toml
[project]
requires-python = ">=3.14"

[tool.sqlty]
python-version = "3.15"
```

```python
by_id = "--sql\nSELECT name FROM users WHERE id = %(id)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByIdParams(typing.TypedDict, closed=True):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: by_id = SQL[tuple[str], ByIdParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
```

## Python 3.14 keeps them open

`typing.TypedDict` takes `closed` from Python 3.15 on.

```toml
[project]
requires-python = ">=3.14"
```

```python
by_id = "--sql\nSELECT name FROM users WHERE id = %(id)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByIdParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: by_id = SQL[tuple[str], ByIdParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
```

## Unknown parameters are `typing.Any`, cast ones the cast type

```python
q = "--sql\nSELECT name, %s::INTEGER AS n FROM users WHERE %s IS NULL"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[str, int | None], tuple[int | None, typing.Any]]("--sql\nSELECT name, %s::INTEGER AS n FROM users WHERE %s IS NULL")
```

## An existing wrapper gets its parameters

```python
from sqlty import SQL

q = SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = %s")
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file: q = SQL[tuple[str], tuple[int | None]]("--sql\nSELECT name FROM users WHERE id = %s")
```

## Written parameters are kept

```python
from sqlty import SQL

q = SQL[tuple[str], tuple[int]]("--sql\nSELECT name FROM users WHERE id = %s")
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file: q = SQL[tuple[str], tuple[int]]("--sql\nSELECT name FROM users WHERE id = %s")
```

## `check --fix` writes them too

```python
from sqlty import SQL

# error: [narrow-type] "SQL[tuple[int]] should be SQL[tuple[str]]"
q = SQL[tuple[int]]("--sql\nSELECT name FROM users WHERE id = %s")
# fixed: from sqlty import SQL
# fixed:
# fixed: q = SQL[tuple[str], tuple[int | None]]("--sql\nSELECT name FROM users WHERE id = %s")
```

## Strip removes them

```python
import typing

from sqlty import SQL


# sqlty: generated
class ByIdParams(typing.TypedDict):
    id: int | None


by_id = SQL[tuple[str], ByIdParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# stripped: by_id = "--sql\nSELECT name FROM users WHERE id = %(id)s"
```


## Classes and imports go above the first query

```python
q = "--sql\nSELECT name FROM users WHERE id = %(id)s"
import os
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class QParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: q = SQL[tuple[str], QParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# rewritten-file: import os
```

## A module that imports `from datetime import datetime` keeps its spelling

Its `datetime` is the class, so parameter types name the classes as row types do.

```python
from datetime import datetime

at = "--sql\nSELECT name FROM users WHERE CAST(born AS timestamp) < %(before)s"
born = "--sql\nSELECT name FROM users WHERE born = %(born)s"
# rewritten-file: from datetime import date
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from datetime import datetime
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class AtParams(typing.TypedDict):
# rewritten-file:     before: datetime | None
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class BornParams(typing.TypedDict):
# rewritten-file:     born: date | None
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: at = SQL[tuple[str], AtParams]("--sql\nSELECT name FROM users WHERE CAST(born AS timestamp) < %(before)s")
# rewritten-file: born = SQL[tuple[str], BornParams]("--sql\nSELECT name FROM users WHERE born = %(born)s")
```

### A `Literal` value named like a class imports nothing

`schema.sql`:

```sql
CREATE TABLE events (id INTEGER PRIMARY KEY, kind TEXT NOT NULL CHECK (kind IN ('date', 'time')));
```

```python
from datetime import datetime

q = "--sql\nSELECT id FROM events WHERE kind = %(kind)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from datetime import datetime
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class QParams(typing.TypedDict):
# rewritten-file:     kind: typing.Literal['date', 'time'] | None
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: q = SQL[tuple[int], QParams]("--sql\nSELECT id FROM events WHERE kind = %(kind)s")
```

## Strip removes a `NoParams` import from an older rewrite

```python
from sqlty import SQL
from sqlty import NoParams

q = SQL[tuple[str], NoParams]("--sql\nSELECT name FROM users")
# stripped: q = "--sql\nSELECT name FROM users"
```


## A query that skips a `$n` gets none

PostgreSQL rejects the query ([`rejected-query`](../../../docs/reference/rules/rejected-query.md)),
so no `P` is written.

```python
q = "--sql\nSELECT name FROM users WHERE name = $1 AND id > $3"
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE name = $1 AND id > $3")
```

## SQLite placeholders

```toml
[tool.sqlty]
dialect = "sqlite"
param-types = true
```

```python
q = "--sql\nSELECT name FROM users WHERE id = ?"
r = "--sql\nSELECT name FROM users WHERE id = :id"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class RParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: q = SQL[tuple[str], tuple[int | None]]("--sql\nSELECT name FROM users WHERE id = ?")
# rewritten-file: r = SQL[tuple[str], RParams]("--sql\nSELECT name FROM users WHERE id = :id")
```

## Enum and `CHECK` columns take their values

A parameter stored in, or compared by `=` or `IN` with, a column of known values (an enum,
a `CHECK` list) is a `Literal` of them, cast or not.

`schema.sql`:

```sql
CREATE TYPE pay_kind AS ENUM ('card', 'iban');
CREATE TABLE payments (
    id INTEGER PRIMARY KEY,
    kind pay_kind NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('new', 'done'))
);
```

```python
a = "--sql\nSELECT id FROM payments WHERE kind = %s"
b = "--sql\nSELECT id FROM payments WHERE status IN (%s, %s)"
c = "--sql\nINSERT INTO payments (id, kind, status) VALUES (%s, %s, %s) RETURNING id"
d = "--sql\nSELECT id FROM payments WHERE kind = %s::pay_kind"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: a = SQL[tuple[int], tuple[typing.Literal['card', 'iban'] | None]]("--sql\nSELECT id FROM payments WHERE kind = %s")
# rewritten-file: b = SQL[tuple[int], tuple[typing.Literal['new', 'done'] | None, typing.Literal['new', 'done'] | None]]("--sql\nSELECT id FROM payments WHERE status IN (%s, %s)")
# rewritten-file: c = SQL[tuple[int], tuple[int, typing.Literal['card', 'iban'], typing.Literal['new', 'done']]]("--sql\nINSERT INTO payments (id, kind, status) VALUES (%s, %s, %s) RETURNING id")
# rewritten-file: d = SQL[tuple[int], tuple[typing.Literal['card', 'iban'] | None]]("--sql\nSELECT id FROM payments WHERE kind = %s::pay_kind")
```

## Turned off

`param-types = false` leaves `SQL[R]`.

```toml
[tool.sqlty]
param-types = false
```

```python
q = "--sql\nSELECT name FROM users WHERE id = %(id)s"
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = %(id)s")
```
