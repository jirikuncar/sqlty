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
