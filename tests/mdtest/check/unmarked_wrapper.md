# The argument of `SQL[...]` needs no marker

`SQL[...]` names its argument a query, so its string literals are read without `--sql`:
checked, rewritten, highlighted and completed like a marked string.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER NOT NULL, name TEXT);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Checked

The error is placed on the name, in a literal of an implicit concatenation too.

```python
from sqlty import SQL

# error[33:37]: [unknown-column] "column `nope` does not exist in `users`"
a = SQL[tuple[int]]("SELECT id, nope FROM users")
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
b = SQL[tuple[str]]("SELECT id FROM users")
# error[+2.23:+2.27]: [unknown-column] "column `nope` does not exist in `users`"
c = SQL[tuple[int]](
    "SELECT id "
    "FROM users WHERE nope = 1"
)
```

## Follows the sqlty import

Only a name an import binds to sqlty's `SQL` reads its argument without a marker.

```python
import sqlty as sy
import sqlty.magic
from other import SQL

# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
a = sy.SQL[tuple[str]]("SELECT id FROM users")
b = SQL[tuple[str]]("SELECT id FROM users")
c = foo.SQL[tuple[str]]("SELECT id FROM users")
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
d = sqlty.SQL[tuple[str]]("SELECT id FROM users")
```

Another `SQL[...]` is not rewritten either.

```python
from other import SQL

q = SQL[tuple[int]]("SELECT id FROM users WHERE id = $1")
# rewritten: from other import SQL
# rewritten:
# rewritten: q = SQL[tuple[int]]("SELECT id FROM users WHERE id = $1")
```

## Fixed

`SELECT *` is expanded in place, without adding a marker.

```python
from sqlty import SQL

q = SQL[tuple[int, str | None]]("SELECT * FROM users")
# fixed: from sqlty import SQL
# fixed:
# fixed: q = SQL[tuple[int, str | None]]("SELECT id::INT, name::TEXT FROM users")
```

## Rewritten

The parameter types are added as for a marked string; a plain string stays as written.

```python
from sqlty import SQL

q = SQL[tuple[int]]("SELECT id FROM users WHERE id = $1")
plain = "SELECT id FROM users"
# rewritten: q = SQL[tuple[int], tuple[int | None]]("SELECT id FROM users WHERE id = $1")
# rewritten: plain = "SELECT id FROM users"
```

## Highlighted

```python
from sqlty import SQL

q = SQL[tuple[int]]("SELECT id FROM users")
# highlighted: keyword SELECT
# highlighted: property id
# highlighted: keyword FROM
# highlighted: class users
```

## Completed

```python
from sqlty import SQL

q = SQL[tuple[int]]("SELECT id FROM users WHERE na<CURSOR>")
# completions: name column users
```

## Passed to a call

A call that runs the query reads it, against its own database.

```toml
[tool.sqlty.databases.analytics]
schema = "analytics.sql"

[[tool.sqlty.databases.analytics.functions]]
import-path = "pkg.warehouse.fetch"
query-param = "query"
```

`analytics.sql`:

```sql
CREATE TABLE events (n INTEGER NOT NULL);
```

`pkg/warehouse.py`:

```python
def fetch(query: str) -> list[tuple[int]]: ...
```

```python
from pkg.warehouse import fetch
from sqlty import SQL

# error:
fetch(SQL[tuple[int]]("SELECT n FROM events"))
```

## Passed to a driver call

The call checks the query, and the declared row type is still checked against it.

```python
import psycopg
from sqlty import SQL

def f(cur: psycopg.Cursor) -> None:
    # error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
    cur.execute(SQL[tuple[str]]("SELECT id FROM users"))
    # error: [unknown-column] "column `nope` does not exist in `users`"
    cur.execute(SQL[tuple[int]]("SELECT nope FROM users"))
```
