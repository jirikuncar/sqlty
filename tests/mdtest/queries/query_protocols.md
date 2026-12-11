# Typed functions for queries in `.sql` files

aiosql builds one function per named query at run time, so type checkers see `Any`. A
`Protocol` given to `typing.cast` around `aiosql.from_path` types them, and `check` keeps it
in step with the file.

```toml
[tool.sqlty]
schema = "schema.sql"
queries = ["sql/users.sql"]
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
```

`sql/users.sql`:

```sql
-- name: get-user(id)^
SELECT id, name, email FROM users WHERE id = :id;

-- name: list-names()
SELECT name FROM users;

-- name: count-users()$
SELECT count(*) FROM users;

-- name: rename(name, id)!
UPDATE users SET name = :name WHERE id = :id;

-- name: add-user<!
INSERT INTO users (name) VALUES (:name);

-- name: add-many*!
INSERT INTO users (name) VALUES (:name);

-- name: reset#
DELETE FROM users WHERE true;
```

## `rewrite` writes the protocol

```python
import aiosql

queries = aiosql.from_path("sql/users.sql", "sqlite3")
# rewritten-file: import collections.abc
# rewritten-file: import sqlite3
# rewritten-file: import typing
# rewritten-file: import aiosql
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class AddManyParams(typing.TypedDict):
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersQueries(typing.Protocol):
# rewritten-file:     def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# rewritten-file:     def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
# rewritten-file:     def count_users(self, conn: sqlite3.Connection) -> int | None: ...
# rewritten-file:     def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
# rewritten-file:     def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
# rewritten-file:     def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...
# rewritten-file:     def reset(self, conn: sqlite3.Connection) -> str: ...
# rewritten-file:
# rewritten-file:
# rewritten-file: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
```

### Rows stay tuples with `row-style`

The driver returns tuples, whatever `row-style` says.

```toml
[tool.sqlty]
row-style = "namedtuple"
```

```python
import aiosql

queries = aiosql.from_path("sql/users.sql", "sqlite3")
# rewritten-file: import collections.abc
# rewritten-file: import sqlite3
# rewritten-file: import typing
# rewritten-file: import aiosql
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class AddManyParams(typing.TypedDict):
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersQueries(typing.Protocol):
# rewritten-file:     def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# rewritten-file:     def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
# rewritten-file:     def count_users(self, conn: sqlite3.Connection) -> int | None: ...
# rewritten-file:     def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
# rewritten-file:     def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
# rewritten-file:     def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...
# rewritten-file:     def reset(self, conn: sqlite3.Connection) -> str: ...
# rewritten-file:
# rewritten-file:
# rewritten-file: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
```

## Two calls share one class, and a taken name gets a number

```python
import aiosql


class UsersQueries:
    pass


a = aiosql.from_path("sql/users.sql", "sqlite3")
b = aiosql.from_path("sql/users.sql", "sqlite3")
# rewritten-file: import collections.abc
# rewritten-file: import sqlite3
# rewritten-file: import typing
# rewritten-file: import aiosql
# rewritten-file:
# rewritten-file:
# rewritten-file: class UsersQueries:
# rewritten-file:     pass
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class AddManyParams(typing.TypedDict):
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersQueries2(typing.Protocol):
# rewritten-file:     def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# rewritten-file:     def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
# rewritten-file:     def count_users(self, conn: sqlite3.Connection) -> int | None: ...
# rewritten-file:     def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
# rewritten-file:     def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
# rewritten-file:     def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...
# rewritten-file:     def reset(self, conn: sqlite3.Connection) -> str: ...
# rewritten-file:
# rewritten-file:
# rewritten-file: a = typing.cast(UsersQueries2, aiosql.from_path("sql/users.sql", "sqlite3"))
# rewritten-file: b = typing.cast(UsersQueries2, aiosql.from_path("sql/users.sql", "sqlite3"))
```

## An up-to-date protocol passes, `--fix` leaves it, `strip` removes it

The call may be imported under another name.

```python
import collections.abc
import sqlite3
import typing

from aiosql import from_path


# sqlty: generated
class AddManyParams(typing.TypedDict):
    name: str


# sqlty: generated
class UsersQueries(typing.Protocol):
    def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
    def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
    def count_users(self, conn: sqlite3.Connection) -> int | None: ...
    def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
    def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
    def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...
    def reset(self, conn: sqlite3.Connection) -> str: ...


queries = typing.cast(UsersQueries, from_path("sql/users.sql", "sqlite3"))
# error:
# fixed: import collections.abc
# fixed: import sqlite3
# fixed: import typing
# fixed:
# fixed: from aiosql import from_path
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class AddManyParams(typing.TypedDict):
# fixed:     name: str
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class UsersQueries(typing.Protocol):
# fixed:     def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# fixed:     def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
# fixed:     def count_users(self, conn: sqlite3.Connection) -> int | None: ...
# fixed:     def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
# fixed:     def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
# fixed:     def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...
# fixed:     def reset(self, conn: sqlite3.Connection) -> str: ...
# fixed:
# fixed:
# fixed: queries = typing.cast(UsersQueries, from_path("sql/users.sql", "sqlite3"))
# stripped: from aiosql import from_path
# stripped:
# stripped: queries = from_path("sql/users.sql", "sqlite3")
```

## A stale generated protocol is rewritten

A generated class that no longer matches the file, after a column changed type and a query
was renamed, becomes what `rewrite` would write.

```python
import collections.abc
import sqlite3
import typing

import aiosql


# sqlty: generated
class AddManyParams(typing.TypedDict):
    name: str


# sqlty: generated
class UsersQueries(typing.Protocol):
    # error: [narrow-type]
    def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, int, str | None] | None: ...
    # error: [stale-query-protocol] "`sql/users.sql` has no query `list_all`"
    def list_all(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
    def count_users(self, conn: sqlite3.Connection) -> int | None: ...
    def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
    def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
    def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...
    def reset(self, conn: sqlite3.Connection) -> str: ...


# error: [stale-query-protocol] "`UsersQueries` has no method for query `list_names` of `sql/users.sql`"
queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
# fixed: import collections.abc
# fixed: import sqlite3
# fixed: import typing
# fixed:
# fixed: import aiosql
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class AddManyParams(typing.TypedDict):
# fixed:     name: str
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class UsersQueries(typing.Protocol):
# fixed:     def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# fixed:     def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
# fixed:     def count_users(self, conn: sqlite3.Connection) -> int | None: ...
# fixed:     def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
# fixed:     def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
# fixed:     def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...
# fixed:     def reset(self, conn: sqlite3.Connection) -> str: ...
# fixed:
# fixed:
# fixed: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
```

## A hand-written protocol is checked

Rows are the driver's tuples, so a class row is `tuple-rows`. The `_cursor` methods aiosql
adds for selects may be declared and are not checked.

```python
import sqlite3
from collections.abc import Iterator
from typing import NamedTuple, Protocol, cast

import aiosql


class User(NamedTuple):
    id: int
    name: str
    email: str | None


class UsersQueries(Protocol):
    # error: [tuple-rows]
    def get_user(self, conn: sqlite3.Connection, *, id: int) -> User | None: ...
    # error: [stale-query-protocol] "`list_names` of `sql/users.sql` returns `collections.abc.Iterator[...]`, not `list[...]`"
    def list_names(self, conn: sqlite3.Connection) -> list[tuple[str]]: ...
    def list_names_cursor(self, conn: sqlite3.Connection) -> object: ...
    # error: [stale-type]
    def count_users(self, conn: sqlite3.Connection) -> object: ...
    # error: [stale-query-protocol] "`rename` of `sql/users.sql` takes `name`, `id`, not `new_name`, `id`"
    def rename(self, conn: sqlite3.Connection, *, new_name: str, id: int) -> int: ...
    # error: [params-type-mismatch]
    def add_user(self, conn: sqlite3.Connection, *, name: int) -> int | None: ...
    # error: [stale-query-protocol] "`sql/users.sql` has no query `delete_user`"
    def delete_user(self, conn: sqlite3.Connection, *, id: int) -> int: ...


# error: [stale-query-protocol] "`UsersQueries` has no method for query `add_many` of `sql/users.sql`"
# error: [stale-query-protocol] "`UsersQueries` has no method for query `reset` of `sql/users.sql`"
queries = cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
```

## `--fix` only adds methods to a hand-written protocol, and `strip` keeps it

```python
import sqlite3
import typing

import aiosql


class UsersQueries(typing.Protocol):
    def count_users(self, conn: sqlite3.Connection) -> int | None: ...
    def extra(self) -> None: ...


queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
# fixed: import collections.abc
# fixed: import sqlite3
# fixed: import typing
# fixed:
# fixed: import aiosql
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class AddManyParams(typing.TypedDict):
# fixed:     name: str
# fixed:
# fixed:
# fixed: class UsersQueries(typing.Protocol):
# fixed:     def count_users(self, conn: sqlite3.Connection) -> int | None: ...
# fixed:     def extra(self) -> None: ...
# fixed:     def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# fixed:     def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
# fixed:     def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
# fixed:     def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
# fixed:     def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...
# fixed:     def reset(self, conn: sqlite3.Connection) -> str: ...
# fixed:
# fixed:
# fixed: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
```

`strip` of the fixed file keeps the hand-written class and the generated `TypedDict` it
names.

```python
import collections.abc
import sqlite3
import typing

import aiosql


# sqlty: generated
class AddManyParams(typing.TypedDict):
    name: str


class UsersQueries(typing.Protocol):
    def count_users(self, conn: sqlite3.Connection) -> int | None: ...
    def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...


queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
# stripped: import collections.abc
# stripped: import sqlite3
# stripped: import typing
# stripped:
# stripped: import aiosql
# stripped:
# stripped:
# stripped: # sqlty: generated
# stripped: class AddManyParams(typing.TypedDict):
# stripped:     name: str
# stripped:
# stripped:
# stripped: class UsersQueries(typing.Protocol):
# stripped:     def count_users(self, conn: sqlite3.Connection) -> int | None: ...
# stripped:     def add_many(self, conn: sqlite3.Connection, params: collections.abc.Iterable[AddManyParams], /) -> int: ...
# stripped:
# stripped:
# stripped: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
```

## Async and PostgreSQL drivers

Plain selects return an async iterator; the other methods are coroutines.

```python
import aiosql

queries = aiosql.from_path("sql/users.sql", "aiosqlite")
# rewritten-file: import collections.abc
# rewritten-file: import typing
# rewritten-file: import aiosql
# rewritten-file: import aiosqlite
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class AddManyParams(typing.TypedDict):
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersQueries(typing.Protocol):
# rewritten-file:     async def get_user(self, conn: aiosqlite.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# rewritten-file:     def list_names(self, conn: aiosqlite.Connection) -> collections.abc.AsyncIterator[tuple[str]]: ...
# rewritten-file:     async def count_users(self, conn: aiosqlite.Connection) -> int | None: ...
# rewritten-file:     async def rename(self, conn: aiosqlite.Connection, *, name: str, id: int) -> int: ...
# rewritten-file:     async def add_user(self, conn: aiosqlite.Connection, *, name: str) -> int | None: ...
# rewritten-file:     async def add_many(self, conn: aiosqlite.Connection, params: collections.abc.Iterable[AddManyParams], /) -> None: ...
# rewritten-file:     async def reset(self, conn: aiosqlite.Connection) -> str: ...
# rewritten-file:
# rewritten-file:
# rewritten-file: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "aiosqlite"))
```

### PostgreSQL

`psycopg` returns the single column of `<!` and a status message for `#` that may be
`None`; `apsycopg` returns the whole row of `<!`.

```toml
[tool.sqlty]
dialect = "postgres"
```

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, name TEXT NOT NULL, email TEXT);
```

`sql/users.sql`:

```sql
-- name: add-user<!
INSERT INTO users (name) VALUES (:name) RETURNING id;

-- name: reset#
DELETE FROM users WHERE true;
```

```python
import aiosql

queries = aiosql.from_path("sql/users.sql", "psycopg")
# rewritten-file: import typing
# rewritten-file: import aiosql
# rewritten-file: import psycopg
# rewritten-file: import psycopg.rows
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersQueries(typing.Protocol):
# rewritten-file:     def add_user(self, conn: psycopg.Connection[psycopg.rows.TupleRow], *, name: str) -> int | None: ...
# rewritten-file:     def reset(self, conn: psycopg.Connection[psycopg.rows.TupleRow]) -> str | None: ...
# rewritten-file:
# rewritten-file:
# rewritten-file: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "psycopg"))
```

```python
import aiosql

queries = aiosql.from_path("sql/users.sql", "apsycopg")
# rewritten-file: import typing
# rewritten-file: import aiosql
# rewritten-file: import psycopg
# rewritten-file: import psycopg.rows
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersQueries(typing.Protocol):
# rewritten-file:     async def add_user(self, conn: psycopg.AsyncConnection[psycopg.rows.TupleRow], *, name: str) -> tuple[int] | None: ...
# rewritten-file:     async def reset(self, conn: psycopg.AsyncConnection[psycopg.rows.TupleRow]) -> str | None: ...
# rewritten-file:
# rewritten-file:
# rewritten-file: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "apsycopg"))
```

## Left alone

A path that is not a literal, a file `queries` does not match, a driver out of scope, a
call with more arguments and a `cast` to anything but a `Protocol` are neither checked nor
rewritten.

```python
import typing

import aiosql

path = "sql/users.sql"
a = aiosql.from_path(path, "sqlite3")
b = aiosql.from_path("sql/other.sql", "sqlite3")
c = aiosql.from_path("sql/users.sql", "asyncpg")
d = aiosql.from_path("sql/users.sql", "sqlite3", kwargs_only=False)
e = typing.cast(object, aiosql.from_path("sql/users.sql", "sqlite3"))
# error:
# rewritten-file: import typing
# rewritten-file:
# rewritten-file: import aiosql
# rewritten-file:
# rewritten-file: path = "sql/users.sql"
# rewritten-file: a = aiosql.from_path(path, "sqlite3")
# rewritten-file: b = aiosql.from_path("sql/other.sql", "sqlite3")
# rewritten-file: c = aiosql.from_path("sql/users.sql", "asyncpg")
# rewritten-file: d = aiosql.from_path("sql/users.sql", "sqlite3", kwargs_only=False)
# rewritten-file: e = typing.cast(object, aiosql.from_path("sql/users.sql", "sqlite3"))
```
