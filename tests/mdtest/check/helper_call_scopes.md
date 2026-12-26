# Helper calls in nested scopes

Bodies that never mention a helper are not searched for calls; the others are,
at any depth.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email VARCHAR(255));
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

## Nested scopes and calls that are not followed

A call in a nested function of a method is found. A helper called through a subscript, a `**`
mapping for a helper's `**params`, a query built by a call, one looked up by a key that is not a
string and a generator argument leave their queries unchecked.

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...
def run(query: Annotated[LiteralString, SQL], **params: object) -> None: ...
def build() -> LiteralString: ...

class Repo:
    def names(self):
        def inner():
            # error: [column-type-mismatch]
            return fetch_all("SELECT name FROM users", int)
        return inner()

def unrelated(x):
    return [a for a in range(x)]

helpers = [fetch_all]
a = helpers[0]("SELECT name FROM users", int)
run("SELECT name FROM users WHERE id = %(id)s", **{"id": 1})
b = fetch_all(build(), int)
c = fetch_all(q for q in ["SELECT name FROM users"])
QUERIES = {1: "SELECT name FROM users"}
d = fetch_all(QUERIES[1], int)

def outer(query: Annotated[LiteralString, SQL]) -> None:
    class Inner:
        def method(self) -> None:
            fetch_all(query, int)
```

## A query variable hidden in a comprehension or a `lambda`

A comprehension or a `lambda` that binds the name of a query variable hides its text, so the
query is not known there. The first iterable of a comprehension and the defaults of a
`lambda` still read the outer variable.

```toml
[tool.sqlty.rules]
dynamic-query = "warn"
```

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...

q = "SELECT missing FROM users"

def comprehensions(queries: list[LiteralString]) -> None:
    q = "SELECT missing FROM users"
    # error: [dynamic-query]
    [fetch_all(q, int) for q in queries]
    # error: [dynamic-query]
    [fetch_all("SELECT id FROM users" + q, int) for q in queries]
    # error: [dynamic-query]
    {0: fetch_all(q, int) for _, q in enumerate(queries)}
    # error: [unknown-column]
    [q for q in fetch_all(q, int)]
    # error: [unknown-column]
    [fetch_all(q, int) for other in queries]
    # error: [unknown-column]
    fetch_all(q, int)

def lambdas() -> None:
    q = "SELECT missing FROM users"
    # error: [dynamic-query]
    (lambda q: fetch_all(q, int))("SELECT id FROM users")
    # error: [unknown-column]
    (lambda q=fetch_all(q, int): q)()
    # error: [unknown-column]
    (lambda other: fetch_all(q, int))(None)

# error: [dynamic-query]
module = [fetch_all(q, int) for q in ["SELECT id FROM users"]]
# error: [unknown-column]
module = fetch_all(q, int)
```

A name the query does not take its text from does not hide it, and a condition on a hidden
name says nothing about the outer one.

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...

def column(wide: bool) -> LiteralString:
    return "missing" if wide else "id"

def called(flags: list[bool]) -> None:
    # error: [unknown-column]
    [fetch_all("SELECT " + column(flag) + " FROM users", int) for flag in flags]

def condition(flag: bool, flags: list[bool]) -> None:
    if flag:
        return
    # error: [unknown-column]
    [fetch_all("SELECT missing FROM users" if flag else "SELECT id FROM users", int) for flag in flags]

def hidden_function(columns: list) -> None:
    # error: [dynamic-query]
    [fetch_all("SELECT " + column(True) + " FROM users", int) for column in columns]

def forwards(query: Annotated[LiteralString, SQL], queries: list[LiteralString]) -> None:
    fetch_all(query, int)
    # error: [dynamic-query]
    [fetch_all(query, int) for query in queries]
```

## A query variable in a class body or a default

A comprehension or a `lambda` in a class body does not see the query the body binds. A query
the body itself reads from a variable is not followed. A default is read outside its function.

```toml
[tool.sqlty.rules]
dynamic-query = "warn"
```

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...

def class_body() -> None:
    q = "SELECT missing FROM users"
    class Holder:
        q = "SELECT id FROM users"
        # error: [dynamic-query]
        rows = fetch_all(q, int)
        # error: [unknown-column]
        rest = [fetch_all(q, int) for _ in range(2)]
        # error: [unknown-column]
        later = lambda: fetch_all(q, int)

def default() -> None:
    q = "SELECT missing FROM users"
    # error: [unknown-column]
    def inner(q: LiteralString = str(fetch_all(q, int))) -> None: ...
```

## A query variable declared `global`

A function that declares the name `global` reads the module's text, not that of a function
around it. One that also assigns it is not followed.

```toml
[tool.sqlty.rules]
dynamic-query = "warn"
```

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...

q = "SELECT missing FROM users"

def around(q: Annotated[LiteralString, SQL]) -> None:
    fetch_all(q, int)
    def module_name() -> None:
        global q
        # error: [unknown-column]
        fetch_all(q, int)
        def nested() -> None:
            # error: [unknown-column]
            fetch_all(q, int)

def assigned() -> None:
    global q
    q = "SELECT id FROM users"
    # error: [dynamic-query]
    fetch_all(q, int)
```

### A composition

```python
from typing import Annotated
from psycopg import sql
from sqlty import SQL

def run(query: Annotated[sql.Composable, SQL]) -> None: ...

q = sql.SQL("SELECT missing FROM users")
p = sql.SQL("SELECT id FROM users")

def around() -> None:
    q = sql.SQL("SELECT id FROM users")
    def module_name() -> None:
        global q
        # error: [unknown-column]
        run(q)
    run(q)

def assigned() -> None:
    global p
    p = sql.SQL("SELECT missing FROM users")

def read() -> None:
    run(p)
```

## Helpers re-exported under another name

A module that imports a helper `as` another name re-exports it under that name, and a
module that imports that name `as` a third re-exports it again. The `with ... as` and
`except ... as` of a module are not imports.

`pkg/db.py`:

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...
```

`pkg/api.py`:

```python
from pkg.db import (
    fetch_all as rows,  # all the rows (as a list)
)

def read(path: str) -> str:
    with open(path) as f:
        return f.read()
```

`pkg/short.py`:

```python
from pkg.api import rows as r
```

### Called under either name or beside a helper of the module's own

A module that imports a helper and defines one of its own finds calls to both.

```python
from typing import Annotated, LiteralString
from sqlty import SQL
from pkg.api import rows
from pkg.short import r

try:
    pass
except ValueError as e:
    pass

def fetch_own[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...

def read():
    # error: [column-type-mismatch]
    return fetch_own("SELECT name FROM users", tuple[int])

# error: [column-type-mismatch]
rows("SELECT name FROM users", tuple[int])
# error: [column-type-mismatch]
r("SELECT name FROM users", tuple[int])
```

### Called with compatibility characters

Python reads a name in NFKC form, so a call spelled in fullwidth letters calls the helper.

```python
from pkg.db import ｆｅｔｃｈ＿ａｌｌ

def read():
    # error: [column-type-mismatch]
    return ｆｅｔｃｈ＿ａｌｌ("SELECT name FROM users", tuple[int])
```

## A configured helper called in its own module

A `[[functions]]` helper is found when its own module calls it by its bare name, at module
level and in nested scopes, like a helper annotated `SQL`.

```toml
[[tool.sqlty.functions]]
import-path = "pkg.mod._count"
query-param = "query"
```

`pkg/mod.py`:

```python
def _count(conn, query: str) -> int: ...

# error: [unknown-column]
total = _count(None, "SELECT nope FROM users")

def use(conn) -> int:
    # error: [unknown-column]
    return _count(conn, "SELECT nope FROM users")

class Repo:
    def count(self, conn) -> int:
        def inner() -> int:
            # error: [unknown-column]
            return _count(conn, "SELECT nope FROM users")
        return inner()
```

### In a package's `__init__.py`

```toml
[[tool.sqlty.functions]]
import-path = "pkg._run"
query-param = "query"
```

`pkg/__init__.py`:

```python
def _run(query: str) -> None: ...

# error: [unknown-column]
_run("SELECT nope FROM users")
```
