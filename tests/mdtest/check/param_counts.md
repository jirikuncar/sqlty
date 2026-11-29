# Check the number of query parameters

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Positional placeholders

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...]) -> None: ...

execute("DELETE FROM users WHERE id = %s AND name = %s", (1, "a"))
# error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
execute("DELETE FROM users WHERE id = %s AND name = %s", (1,))
# error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
execute("DELETE FROM users WHERE id = %s", (1, 2))
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
# error: [param-count-mismatch] "query has 0 parameters, the call passes 1"
execute("DELETE FROM users", (1,))
```

## A query without parameters takes no keys

psycopg and sqlite3 ignore a mapping when the query has no placeholders, so
[`extra-param`](../../../docs/reference/rules/extra-param.md) warns. An empty one
passes nothing.

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: dict[str, object], /) -> None: ...

# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
execute("DELETE FROM users", {})
# error: [extra-param] "call passes extra parameter 'id'"
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
execute("DELETE FROM users", {"id": 1})
# error: [extra-param] "call passes extra parameters 'id', 'name'"
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
execute("DELETE FROM users", {"id": 1, "name": "a"})
```

## Extra parameters can fail the check

```toml
[tool.sqlty.rules]
extra-param = "error"
```

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: dict[str, object], /) -> None: ...

# error: [extra-param] "call passes extra parameter 'age'"
# error: [param-count-mismatch] "call is missing parameter 'id'"
execute("DELETE FROM users WHERE id = %(id)s", {"age": 3})
```

## Numbered placeholders

`$2` alone means two parameters, as the server counts them.

```python
from typing import Annotated, LiteralString
from sqlty import SQL

async def fetch(query: Annotated[LiteralString, SQL], *args: object) -> list[object]: ...

async def main() -> None:
    await fetch("SELECT id FROM users WHERE id = $1 OR age = $1", 1)
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    await fetch("SELECT id FROM users WHERE id = $2", 1)
    # error: [param-count-mismatch] "query has 1 parameter, the call passes 0"
    await fetch("SELECT id FROM users WHERE id = $1")
```

## Named placeholders

A name used twice is one parameter.

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: dict[str, object], /) -> None: ...

execute("DELETE FROM users WHERE id = %(id)s OR age = %(id)s", {"id": 1})
# error: [param-count-mismatch] "call is missing parameter 'name'"
execute("DELETE FROM users WHERE id = %(id)s AND name = %(name)s", {"id": 1})
# error: [extra-param] "call passes extra parameter 'age'"
execute("DELETE FROM users WHERE id = %(id)s", {"id": 1, "age": 3})
# error: [extra-param] "call passes extra parameter 'ident'"
# error: [param-count-mismatch] "call is missing parameter 'id'"
execute("DELETE FROM users WHERE id = %(id)s", {"ident": 1})
```

## Placeholders anywhere in the query

The parameters of a query come from the same parse as its columns, so a placeholder
counts wherever it is: a `LIMIT`, a later line, next to an escaped `%%`.

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: dict[str, object], /) -> None: ...

# error: [param-count-mismatch] "call is missing parameter 'limit'"
execute("SELECT name FROM users\nWHERE id = %(id)s\nLIMIT %(limit)s", {"id": 1})
# error: [param-count-mismatch] "call is missing parameter 'id'"
execute("SELECT name, age %% 2 AS parity FROM users WHERE id = %(id)s", {})
```

## Positional arguments for named placeholders are not compared

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...]) -> None: ...

execute("DELETE FROM users WHERE id = %(id)s", (1, 2))
# error:
```

## Unspelled arguments are not compared

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...]) -> None: ...

def f(args, *rest):
    execute("DELETE FROM users WHERE id = %s", args)
    execute("DELETE FROM users WHERE id = %s AND age = %s", (*rest,))
# error:
```

## Rule configuration

```toml
[tool.sqlty.rules]
param-count-mismatch = "warn"
```

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...]) -> None: ...

# error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
execute("DELETE FROM users WHERE id = %s", (1, 2))
```
