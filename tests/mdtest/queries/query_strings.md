# Which strings are a query

A string is a query exactly when `sqlty check` checks it: it carries the `--sql` marker or is passed
to a helper `sqlty` knows (a parameter marked `Annotated[LiteralString, SQL]`, a function in
`[[tool.sqlty.functions]]` or a method of a receiver whose class is evident). Each case puts the
cursor in `lower(email)`: a query answers completion, hover, definition, signature help and
highlighting, any other string none of them.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
```

```toml
[tool.sqlty]
schema = "schema.sql"

[[tool.sqlty.functions]]
import-path = "pkg.db.fetch_all"
query-param = "query"
```

`pkg/db.py`:

```python
from typing import LiteralString

def fetch_all(query: LiteralString) -> list[tuple[int]]: ...
```

## Strings that are a query

```python
q = "--sql\nSELECT lower(em<CURSOR>ail) FROM users"
# completions: email column users
# hover: Column `email` of `users`: `TEXT NULL`
# definition: schema.sql:1 email
# signature: > lower(**text**) -> text
# signature: lower(anyrange) -> anyelement
# signature: lower(anymultirange) -> anyelement
# highlighted: comment --sql
# highlighted: keyword SELECT
# highlighted: function.defaultLibrary lower
# highlighted: property email
# highlighted: keyword FROM
# highlighted: class users
```

The `SQL[T](...)` wrapper, the `-- sql` spelling in a triple-quoted string and adjacent literals are the same query.

```python
q = SQL[tuple[str | None]]("--sql\nSELECT lower(em<CURSOR>ail) FROM users")
# completions: email column users
# hover: Column `email` of `users`: `TEXT NULL`
# definition: schema.sql:1 email
```

```python
q = """-- sql
SELECT lower(em<CURSOR>ail) FROM users"""
# completions: email column users
# hover: Column `email` of `users`: `TEXT NULL`
# definition: schema.sql:1 email
```

```python
q = (
    "--sql\n"
    "SELECT lower(em<CURSOR>ail) "
    "FROM users"
)
# completions: email column users
# hover: Column `email` of `users`: `TEXT NULL`
# definition: schema.sql:1 email
```

A parameter marked `Annotated[LiteralString, SQL]` needs no marker.

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T]) -> list[T]: ...
```

```python
fetch_all("SELECT lower(em<CURSOR>ail) FROM users", tuple[str | None])
# completions: email column users
# hover: Column `email` of `users`: `TEXT NULL`
# definition: schema.sql:1 email
# signature: > lower(**text**) -> text
# signature: lower(anyrange) -> anyelement
# signature: lower(anymultirange) -> anyelement
# highlighted: keyword SELECT
# highlighted: function.defaultLibrary lower
# highlighted: property email
# highlighted: keyword FROM
# highlighted: class users
```

A configured function takes the query by keyword, and a method of a receiver whose class is evident is a query too.

```python
from pkg.db import fetch_all

fetch_all(query="SELECT lower(em<CURSOR>ail) FROM users")
# completions: email column users
# hover: Column `email` of `users`: `TEXT NULL`
# definition: schema.sql:1 email
```

```python
from typing import Annotated, LiteralString
from sqlty import SQL

class Db:
    def fetch_one[T](self, query: Annotated[LiteralString, SQL], form: type[T]) -> T: ...
```

```python
db = Db()
db.fetch_one("SELECT lower(em<CURSOR>ail) FROM users", str)
# completions: email column users
# hover: Column `email` of `users`: `TEXT NULL`
# definition: schema.sql:1 email
```

## Strings that are not

No marker, a call to anything else, a variable (the string is not at the call), an f-string, a bytes string, `--sql` followed by a space (a SQL comment, still highlighted as one) and a Python comment answer none of the editor features.

```python
q = "SELECT lower(em<CURSOR>ail) FROM users"
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

```python
def run(query: str) -> None: ...

run("SELECT lower(em<CURSOR>ail) FROM users")
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

```python
query = "SELECT lower(email) FROM users"
run(query<CURSOR>)
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

```python
table = "users"
q = f"--sql\nSELECT lower(em<CURSOR>ail) FROM {table}"
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

```python
q = b"--sql\nSELECT lower(em<CURSOR>ail) FROM users"
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

```python
q = "--sql SELECT lower(em<CURSOR>ail) FROM users"
# completions: None
# hover: None
# definition: None
# signature: None
```

```python
# q = "--sql\nSELECT lower(em<CURSOR>ail) FROM users"
x = 1
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```
