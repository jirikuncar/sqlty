# Which strings are a query

A string is a query exactly when `sqlty check` checks it, and then every editor feature reads it:
completion, hover, go to definition, signature help and highlighting. Each case below puts the
cursor in `lower(email)` and asserts all five, so a string that is a query answers each of them and a
string that is not answers none. A string is a query when it carries the `--sql` marker or is
passed to a helper `sqlty` knows: a parameter marked `Annotated[LiteralString, SQL]`, a function
in `[[tool.sqlty.functions]]` or a method of a receiver whose class is evident.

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

### The marker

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

### Wrapped in `SQL[T](...)`

```python
from sqlty import SQL

q = SQL[tuple[str | None]]("--sql\nSELECT lower(em<CURSOR>ail) FROM users")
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

### Triple-quoted, with the `-- sql` spelling

```python
q = """-- sql
SELECT lower(em<CURSOR>ail) FROM users"""
# completions: email column users
# hover: Column `email` of `users`: `TEXT NULL`
# definition: schema.sql:1 email
# signature: > lower(**text**) -> text
# signature: lower(anyrange) -> anyelement
# signature: lower(anymultirange) -> anyelement
# highlighted: comment -- sql
# highlighted: keyword SELECT
# highlighted: function.defaultLibrary lower
# highlighted: property email
# highlighted: keyword FROM
# highlighted: class users
```

### Adjacent literals

Adjacent literals are one query.

```python
q = (
    "--sql\n"
    "SELECT lower(em<CURSOR>ail) "
    "FROM users"
)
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

### Annotated helper

No `--sql` marker is needed.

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

### Configured function

The query can be passed by keyword.

```python
from pkg.db import fetch_all

fetch_all(query="SELECT lower(em<CURSOR>ail) FROM users")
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

### Method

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
# signature: > lower(**text**) -> text
# signature: lower(anyrange) -> anyelement
# signature: lower(anymultirange) -> anyelement
# highlighted: keyword SELECT
# highlighted: function.defaultLibrary lower
# highlighted: property email
# highlighted: keyword FROM
# highlighted: class users
```

## Strings that are not

### Without a marker

```python
q = "SELECT lower(em<CURSOR>ail) FROM users"
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

### A call to anything else

```python
def run(query: str) -> None: ...

run("SELECT lower(em<CURSOR>ail) FROM users")
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

### A variable

The string is not at the call, so it is not a query there.

```python
query = "SELECT lower(email) FROM users"
run(query<CURSOR>)
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

### An f-string

```python
table = "users"
q = f"--sql\nSELECT lower(em<CURSOR>ail) FROM {table}"
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

### A bytes string

```python
q = b"--sql\nSELECT lower(em<CURSOR>ail) FROM users"
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```

### A SQL comment

`--sql` followed by a space makes the whole line a SQL comment, so the string is no query.

```python
q = "--sql SELECT lower(em<CURSOR>ail) FROM users"
# completions: None
# hover: None
# definition: None
# signature: None
```

### A Python comment

```python
# q = "--sql\nSELECT lower(em<CURSOR>ail) FROM users"
x = 1
# completions: None
# hover: None
# definition: None
# signature: None
# highlighted: None
```
