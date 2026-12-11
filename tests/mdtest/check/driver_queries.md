# Queries of driver calls

The query of a driver call is read as the query of a helper call is: a literal, a name
bound to one, a `psycopg.sql` composition, a concatenation or variants. A query it cannot
read is reported as a helper's is.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.rules]
dynamic-query = "warn"
```

## A composition

<!-- mdtest:xfail driver calls read literals and names bound to them only -->

```python
from typing import Any

from psycopg import AsyncConnection, sql


async def composed(conn: AsyncConnection[Any]) -> None:
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await conn.execute(sql.SQL("SELECT {} FROM users").format(sql.Identifier("nope")))


async def joined(conn: AsyncConnection[Any]) -> None:
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await conn.execute(sql.SQL(", ").join([sql.SQL("SELECT id"), sql.SQL("nope FROM users")]))


async def unmodelled(conn: AsyncConnection[Any], column: str) -> None:
    # error: [unchecked-query]
    await conn.execute(sql.SQL("SELECT {} FROM users").format(sql.SQL(column)))
```

## A concatenation

<!-- mdtest:xfail driver calls read literals and names bound to them only -->

```python
from typing import Any

from psycopg import AsyncConnection

WHERE = " WHERE nope = %s"


async def joined(conn: AsyncConnection[Any]) -> None:
    # error: [unknown-column] "column `nope` does not exist in `users`"
    await conn.execute("DELETE FROM users" + WHERE, (1,))
```

## Variants

Each variant is checked, its parameters too.

<!-- mdtest:xfail driver calls read literals and names bound to them only -->

```python
from typing import Any, LiteralString

from psycopg import AsyncConnection, sql


async def branches(conn: AsyncConnection[Any], by_name: bool) -> None:
    cond: LiteralString
    if by_name:
        cond = "nope = %s"
    else:
        cond = "id = %s"
    # error: [unknown-column] "(variant: line 9)"
    await conn.execute("DELETE FROM users WHERE " + cond, (1,))


async def params(conn: AsyncConnection[Any], both: bool) -> None:
    cond: LiteralString = "id = %s AND name = %s" if both else "id = %s"
    # error: [param-count-mismatch] "(variant: line 16)"
    await conn.execute("DELETE FROM users WHERE " + cond, (1,))


async def inline(conn: AsyncConnection[Any], by_name: bool) -> None:
    # error: [unknown-column] "(variant: line 22)"
    await conn.execute(sql.SQL("SELECT {} FROM users").format(sql.SQL("nope") if by_name else sql.SQL("id")))
```

## A query it cannot read

A parameter, an f-string or the result of an unknown call is reported, as for a helper.

<!-- mdtest:xfail driver calls read literals and names bound to them only -->

```python
from typing import Any

from psycopg import AsyncConnection


async def passed(conn: AsyncConnection[Any], query: str) -> None:
    # error: [dynamic-query]
    await conn.execute(query)


async def formatted(conn: AsyncConnection[Any], column: str) -> None:
    # error: [dynamic-query]
    await conn.execute(f"SELECT {column} FROM users")


async def built(conn: AsyncConnection[Any]) -> None:
    # error: [dynamic-query]
    await conn.execute(make_query())
```

## Receivers that are not evident are not driver calls

```python
def remove(db, query: str) -> None:
    db.execute(query)
    db.execute("DELETE FROM users WHERE nope = 1")
```

## A composition breaks against another schema

<!-- mdtest:xfail driver calls read literals and names bound to them only -->

`against.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
```

```python
from typing import Any

from psycopg import AsyncConnection, sql


async def read(conn: AsyncConnection[Any]) -> None:
    # error: [unknown-column] "column `name` does not exist in `users`"
    await conn.execute(sql.SQL("SELECT {} FROM users").format(sql.Identifier("name")))


async def add(conn: AsyncConnection[Any]) -> None:
    # error: [insert-missing-column] "INSERT into `users` leaves out `email`, which is NOT NULL and has no default"
    await conn.execute(sql.SQL("INSERT INTO {} (id, name) VALUES (%s, %s)").format(sql.Identifier("users")), (1, "a"))
```
