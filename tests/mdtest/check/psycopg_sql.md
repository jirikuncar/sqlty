# psycopg sql.SQL and composed queries

Requires the optional `psycopg` dependency (`sqlty[psycopg]`).

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email VARCHAR(255),
    created_at TIMESTAMP DEFAULT NOW()
);

CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id),
    total NUMERIC(10, 2) NOT NULL,
    status TEXT DEFAULT 'pending',
    created_at TIMESTAMP DEFAULT NOW()
);

CREATE TYPE mood AS ENUM ('sad', 'ok');
CREATE TABLE notes (mood mood NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('a', 'b')), day DATE);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`db.py`:

```python
from typing import Annotated, LiteralString
from psycopg import sql
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...
```

## Composed queries

`{}` and `{name}` are fields of `.format()`. Without it, psycopg sends them as they are,
and the query does not parse.

A name bound once at module or function scope is followed, and so is a module-level
constant used inside `format()`. A `Literal` renders as `NULL`. A dynamic part stays
unchecked, and so does a list filled in place (`append`, `extend`, an item assigned): it is
not the list it was bound to, so a `.join()` of it is dynamic too. `typing.Any` as the row
type opts out explicitly, so it is not reported. A query that is no psycopg composition is
skipped silently. A `--sql` marker inside `sql.SQL` is not a stale rewrite, and one in the
first literal reaches the checks.

```python
import typing as t
from typing import Any
from psycopg import sql
from db import fetch_all

# error: [column-type-mismatch]
names = fetch_all(sql.SQL("SELECT id FROM users"), str)
# error: [unparsed-query] "query does not parse: Expected: identifier, found: { at Line: 1, Column: 18; `{}` is a `.format()` field: fill it with `sql.SQL(...).format(...)`, or pass a value as `%s`"
fetch_all(sql.SQL("UPDATE users SET {} WHERE id = 1 RETURNING id"), int)
# error: [unparsed-query] "query does not parse: Expected: an expression, found: { at Line: 1, Column: 35; `{name}` is a `.format()` field: fill it with `sql.SQL(...).format(...)`, or pass a value as `%s`"
fetch_all(sql.SQL("SELECT id FROM users WHERE name = {name}"), int)
fetch_all(sql.SQL("UPDATE users SET {} WHERE id = 1 RETURNING id").format(sql.SQL("name = 'x'")), int)

# identifiers, joins and placeholders
composed = sql.SQL("SELECT {cols} FROM {table} WHERE id = {id}").format(
    cols=sql.SQL(", ").join([sql.Identifier("id"), sql.Identifier("name")]),
    table=sql.Identifier("users"),
    id=sql.Placeholder("id"),
)
# error: [column-type-mismatch]
rows = fetch_all(composed, tuple[int, int])

# error: [column-type-mismatch]
marked = fetch_all(sql.SQL("--sql\nSELECT {} FROM users").format(sql.Identifier("id")), str)
unwrapped = sql.SQL("--sql\nSELECT id, name FROM users")

COLUMNS = "id, name"
USERS = sql.Identifier("users")

def users() -> None:
    query = sql.Composed([sql.SQL("SELECT " + COLUMNS + " FROM "), USERS])
    # error: [column-type-mismatch]
    fetch_all(query, tuple[int, int])

def by_name(name: str) -> None:
    # error: [column-type-mismatch]
    fetch_all(sql.SQL("SELECT id FROM users WHERE name = {}").format(sql.Literal(name)), str)

def by_column(column: str) -> list[int]:
    # error: [unchecked-query]
    return fetch_all(sql.SQL("SELECT {} FROM users").format(sql.Identifier(column)), int)

def search(name: str | None, email: str | None) -> list[int]:
    parts: list[sql.Composable] = []
    if name is not None:
        parts.append(sql.SQL("name = %(name)s"))
    if email is not None:
        parts.append(sql.SQL("email = %(email)s"))
    query = sql.SQL("SELECT id FROM users WHERE {}").format(sql.SQL(" AND ").join(parts))
    # error: [unchecked-query]
    return fetch_all(query, int)

def replaced(name: str) -> list[int]:
    parts = [sql.SQL("TRUE")]
    parts[0] = sql.SQL("name = %(name)s")
    query = sql.SQL("SELECT id FROM users WHERE {}").format(sql.SQL(" AND ").join(parts))
    # error: [unchecked-query]
    return fetch_all(query, int)

def fixed() -> list[int]:
    parts = [sql.SQL("name IS NOT NULL"), sql.SQL("email IS NOT NULL")]
    query = sql.SQL("SELECT id FROM users WHERE {}").format(sql.SQL(" AND ").join(parts))
    return fetch_all(query, int)

def opted_out(column: str) -> None:
    fetch_all(sql.SQL("SELECT {} FROM users").format(sql.Identifier(column)), Any)
    fetch_all(sql.SQL("SELECT {} FROM users").format(sql.Identifier(column)), t.Any)

def run(query: sql.Composable) -> list[int]:
    return fetch_all(query, int)
```

## Import aliases

```python
from typing import Annotated, LiteralString
from psycopg.sql import SQL as PgSQL, Composable, Identifier
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString | Composable, SQL], form: type[T], /) -> list[T]: ...

# error: [column-type-mismatch]
rows = fetch_all(PgSQL("SELECT id, name FROM {}").format(Identifier("users")), tuple[int, int])
```

```python
import psycopg.sql
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString | psycopg.sql.Composable, SQL], form: type[T], /) -> list[T]: ...

# error: [column-type-mismatch]
rows = fetch_all(psycopg.sql.SQL("SELECT id, name FROM {}").format(psycopg.sql.Identifier("users")), tuple[int, int])
```

```python
import psycopg
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString | psycopg.sql.Composable, SQL], form: type[T], /) -> list[T]: ...

# error: [column-type-mismatch]
rows = fetch_all(psycopg.sql.SQL("SELECT id FROM users"), str)
```

## An inline conditional among the `.format()` arguments

Each arm of a conditional expression passed to `.format()`, by position or keyword, nested or
next to another, is a variant. A condition tested twice takes the same arm both times, also
after the `.format()`. A conditional elsewhere in the composition leaves it unchecked.

```python
from typing import Annotated, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def keyword(c: bool) -> list[tuple[int]]:
    # error: [unknown-column] "(variant: line 12)"
    return fetch_all(sql.SQL("SELECT {x} FROM users").format(x=sql.SQL("nope") if c else sql.SQL("id")), tuple[int])


def positional(c: bool) -> list[tuple[int]]:
    # error: [column-type-mismatch] "(variant: line 16)"
    return fetch_all(sql.SQL("SELECT {} FROM users").format(sql.SQL("id") if c else sql.SQL("name")), tuple[int])


def nested(a: bool, b: bool) -> list[tuple[int]]:
    # error: [column-type-mismatch] "(variant: line 21)"
    return fetch_all(
        sql.SQL("SELECT {} FROM users").format(sql.SQL("id") if a else (sql.SQL("id + 1") if b else sql.SQL("name"))),
        tuple[int],
    )


def same(a: bool) -> list[tuple[int]]:
    # error:
    return fetch_all(
        sql.SQL("SELECT {} FROM {}").format(
            sql.SQL("k") if a else sql.SQL("id"), sql.SQL("(SELECT 1 AS k) t") if a else sql.SQL("users")
        ),
        tuple[int],
    )


def after(a: bool) -> list[tuple[int]]:
    query = sql.SQL("SELECT {} FROM users").format(sql.SQL("name") if a else sql.SQL("id"))
    if a:
        query = sql.SQL("SELECT length({}) FROM users").format(sql.SQL("name"))
    # error:
    return fetch_all(query, tuple[int])


def elsewhere(c: bool) -> list[tuple[int]]:
    # error: [unchecked-query]
    return fetch_all(sql.SQL("SELECT id FROM {}").format(sql.Identifier("users" if c else "orders")), tuple[int])


def two(a: bool, b: bool) -> list[tuple[int, int]]:
    # error: [column-type-mismatch] "(variant: line 49)"
    return fetch_all(
        sql.SQL("SELECT {}, {} FROM users").format(
            sql.SQL("id") if a else sql.SQL("id + 1"), sql.SQL("id") if b else sql.SQL("name")
        ),
        tuple[int, int],
    )
```


### Past `max-query-variants`

The arms multiply, so seven conditionals are 128 variants and thirteen are past the walk's cap.

```python
from typing import Annotated, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def seven(a: bool, b: bool, c: bool, d: bool, e: bool, f: bool, g: bool) -> list[tuple[int]]:
    # error: [unchecked-query] "query has 128 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all(
        sql.SQL("SELECT {} + {} + {} + {} + {} + {} + {}").format(
            sql.SQL("1") if a else sql.SQL("0"), sql.SQL("2") if b else sql.SQL("0"), sql.SQL("3") if c else sql.SQL("0"), sql.SQL("4") if d else sql.SQL("0"), sql.SQL("5") if e else sql.SQL("0"), sql.SQL("6") if f else sql.SQL("0"), sql.SQL("7") if g else sql.SQL("0")
        ),
        tuple[int],
    )


def thirteen(a: bool, b: bool, c: bool, d: bool, e: bool, f: bool, g: bool, h: bool, i: bool, j: bool, k: bool, l: bool, m: bool) -> list[tuple[int]]:
    # error: [unchecked-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all(
        sql.SQL("SELECT {} + {} + {} + {} + {} + {} + {} + {} + {} + {} + {} + {} + {}").format(
            sql.SQL("1") if a else sql.SQL("0"), sql.SQL("2") if b else sql.SQL("0"), sql.SQL("3") if c else sql.SQL("0"), sql.SQL("4") if d else sql.SQL("0"), sql.SQL("5") if e else sql.SQL("0"), sql.SQL("6") if f else sql.SQL("0"), sql.SQL("7") if g else sql.SQL("0"), sql.SQL("8") if h else sql.SQL("0"), sql.SQL("9") if i else sql.SQL("0"), sql.SQL("10") if j else sql.SQL("0"), sql.SQL("11") if k else sql.SQL("0"), sql.SQL("12") if l else sql.SQL("0"), sql.SQL("13") if m else sql.SQL("0")
        ),
        tuple[int],
    )
```

## A class named `Any` does not opt out of unchecked-query

```python
from typing import Annotated, LiteralString
from psycopg import sql
from sqlty import SQL

class Any: ...

def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...

def by_column(column: str) -> list[Any]:
    # error: [unchecked-query]
    return fetch_all(sql.SQL("SELECT {} FROM users").format(sql.Identifier(column)), Any)
```

## A --sql marker inside sql.SQL is left alone by rewrite

`rewrite` leaves it alone:

```python
from psycopg import sql

query = sql.SQL("--sql\nSELECT id::INTEGER FROM users")
# rewritten: from psycopg import sql
# rewritten:
# rewritten: query = sql.SQL("--sql\nSELECT id::INTEGER FROM users")
```

## Rewrite still wraps next to sql.SQL, including with an aliased wrapper

Only a string that is the first argument of a call named `...SQL` is psycopg's;
`SQL[T](...)` and a plain string are rewritten as usual:

```toml
[tool.sqlty]
import-style = "from sqlty import SQL as PgSQL"
```

```python
from psycopg import sql

composed = sql.SQL("--sql\nSELECT id::INTEGER FROM users")
plain = "--sql\nSELECT id::INTEGER FROM users"
wrapped = PgSQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# rewritten: from psycopg import sql
# rewritten:
# rewritten: composed = sql.SQL("--sql\nSELECT id::INTEGER FROM users")
# rewritten: plain = PgSQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# rewritten: wrapped = PgSQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
```

## A Literal is a value of unknown type

`Literal(1)` is `1` and `Literal(None)` is `NULL`, so no rule reports the value as either.

`literals.py`:

```python
import psycopg
from psycopg import sql

def values(conn: psycopg.Connection, value: int) -> None:
    one = sql.Literal(value)
    conn.execute(sql.SQL("INSERT INTO orders (id, user_id, total) VALUES ({}, {}, 1)").format(one, one))
    conn.execute(sql.SQL("SELECT o.id FROM orders o JOIN (SELECT {} AS id) s ON s.id = o.user_id").format(one))
    conn.execute(sql.SQL("SELECT {} AS id UNION SELECT {} UNION SELECT user_id FROM orders").format(one, one))
    conn.execute(sql.SQL("SELECT id FROM orders WHERE user_id = COALESCE({}, {})").format(one, one))
    conn.execute(sql.SQL("SELECT day FROM notes WHERE mood = {} AND kind IN ({}, {})").format(one, one, one))
    conn.execute(sql.SQL("INSERT INTO notes (mood, kind) VALUES ({}, {})").format(one, one))
    conn.execute(sql.SQL("UPDATE notes SET kind = {} WHERE day > DATE {}").format(one, one))
    conn.execute(sql.SQL("SELECT day FROM notes FETCH FIRST {} ROWS ONLY").format(one))
    conn.execute(sql.SQL("COMMENT ON TABLE notes IS {}").format(one))
    conn.execute(sql.SQL("SELECT day FROM notes WHERE day IS NOT {}").format(sql.Literal(None)))
    conn.execute(sql.SQL("SELECT id FROM users WHERE id = {} AND name = %s").format(one), ("a",))
```
