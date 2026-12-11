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
# rewritten-file: class UsersQueries(typing.Protocol):
# rewritten-file:     def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# rewritten-file:     def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
# rewritten-file:     def count_users(self, conn: sqlite3.Connection) -> int | None: ...
# rewritten-file:     def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
# rewritten-file:     def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
# rewritten-file:     def reset(self, conn: sqlite3.Connection) -> str: ...
# rewritten-file:
# rewritten-file:
# rewritten-file: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
```

## `strip` undoes it

```python
import collections.abc
import sqlite3
import typing
import aiosql


# sqlty: generated
class UsersQueries(typing.Protocol):
    def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
    def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
    def count_users(self, conn: sqlite3.Connection) -> int | None: ...
    def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
    def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
    def reset(self, conn: sqlite3.Connection) -> str: ...


queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
# stripped: import aiosql
# stripped:
# stripped: queries = aiosql.from_path("sql/users.sql", "sqlite3")
```

## A hand-written protocol is checked

Row types may be any form `R` takes; the methods, parameter names and return shapes must
match the file.

```python
import sqlite3
from collections.abc import Iterator
from typing import NamedTuple, Protocol, cast

import aiosql


class User(NamedTuple):
    id: int
    name: str
    email: str


class UsersQueries(Protocol):
    # error: [nullable-mismatch] "Column `email` is nullable but `User.email` is `str`; use `str | None`"
    def get_user(self, conn: sqlite3.Connection, *, id: int) -> User | None: ...
    # error: [stale-query-protocol] "`list_names` of `sql/users.sql` returns `Iterator[...]`, not `list[...]`"
    def list_names(self, conn: sqlite3.Connection) -> list[tuple[str]]: ...
    def count_users(self, conn: sqlite3.Connection) -> int | None: ...
    # error: [stale-query-protocol] "`rename` of `sql/users.sql` takes `name`, `id`, not `new_name`, `id`"
    def rename(self, conn: sqlite3.Connection, *, new_name: str, id: int) -> int: ...
    # error: [params-type-mismatch] "Parameter `name` is `str`, not `int`"
    def add_user(self, conn: sqlite3.Connection, *, name: int) -> int | None: ...
    # error: [stale-query-protocol] "`sql/users.sql` has no query `delete_user`"
    def delete_user(self, conn: sqlite3.Connection, *, id: int) -> int: ...


# error: [stale-query-protocol] "`UsersQueries` has no method for query `reset` of `sql/users.sql`"
queries = cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
```

## `check --fix` adds a missing method

A generated class is kept in step; a hand-written one only gains methods.

```python
import sqlite3
import typing

import aiosql


class UsersQueries(typing.Protocol):
    def count_users(self, conn: sqlite3.Connection) -> int | None: ...


queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
# fixed: import collections.abc
# fixed: import sqlite3
# fixed: import typing
# fixed:
# fixed: import aiosql
# fixed:
# fixed:
# fixed: class UsersQueries(typing.Protocol):
# fixed:     def count_users(self, conn: sqlite3.Connection) -> int | None: ...
# fixed:     def get_user(self, conn: sqlite3.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# fixed:     def list_names(self, conn: sqlite3.Connection) -> collections.abc.Iterator[tuple[str]]: ...
# fixed:     def rename(self, conn: sqlite3.Connection, *, name: str, id: int) -> int: ...
# fixed:     def add_user(self, conn: sqlite3.Connection, *, name: str) -> int | None: ...
# fixed:     def reset(self, conn: sqlite3.Connection) -> str: ...
# fixed:
# fixed:
# fixed: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "sqlite3"))
```

## Async drivers

Plain selects return an async iterator; the other methods are coroutines.

```toml
[tool.sqlty]
queries = ["sql/users.sql"]
dialect = "sqlite"
schema = "schema.sql"
```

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
# rewritten-file: class UsersQueries(typing.Protocol):
# rewritten-file:     async def get_user(self, conn: aiosqlite.Connection, *, id: int) -> tuple[int, str, str | None] | None: ...
# rewritten-file:     def list_names(self, conn: aiosqlite.Connection) -> collections.abc.AsyncIterator[tuple[str]]: ...
# rewritten-file:     async def count_users(self, conn: aiosqlite.Connection) -> int | None: ...
# rewritten-file:     async def rename(self, conn: aiosqlite.Connection, *, name: str, id: int) -> int: ...
# rewritten-file:     async def add_user(self, conn: aiosqlite.Connection, *, name: str) -> int | None: ...
# rewritten-file:     async def reset(self, conn: aiosqlite.Connection) -> str: ...
# rewritten-file:
# rewritten-file:
# rewritten-file: queries = typing.cast(UsersQueries, aiosql.from_path("sql/users.sql", "aiosqlite"))
```

## Left alone

A path that is not a literal, a file `queries` does not match, a driver out of scope and a
`cast` to anything but a class are not checked or rewritten.

```python
import typing

import aiosql

path = "sql/users.sql"
a = aiosql.from_path(path, "sqlite3")
b = aiosql.from_path("sql/other.sql", "sqlite3")
c = aiosql.from_path("sql/users.sql", "asyncpg")
d = typing.cast(object, aiosql.from_path("sql/users.sql", "sqlite3"))
# error:
```
