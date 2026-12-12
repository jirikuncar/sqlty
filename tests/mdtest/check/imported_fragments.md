# Fragments from functions of other modules

A function another checked module defines, whose returns are literals, names its module
binds to literals, or conditional expressions of them, is followed like one of the same
module ([query variants](query_variants.md)). A variant chosen there names the line and the
module.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
dynamic-query = "warn"
```

`schema.sql`:

```sql
CREATE TABLE foos (id INTEGER PRIMARY KEY, foo TEXT, n INTEGER NOT NULL);
```

`db.py`:

```python
from typing import Annotated, LiteralString

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...
```

## By name and by module

Its returns may be names its module binds to literals, and a conditional expression of them.
One that returns what the caller passes is read with the caller's argument.

`fragments.py`:

```python
from typing import LiteralString

NULL = "foo IS NULL"
NOT_NULL = "foo IS NOT NULL"


def where(foo: str | None) -> LiteralString:
    return NULL if foo is None else NOT_NULL


def count(*, strict: bool) -> LiteralString:
    if strict:
        return "count(*)"
    return "count(nope)"


def column(name: str) -> str:
    return name
```

```python
import fragments
from fragments import count, where

from db import fetch_all


def find(foo: str | None) -> list[tuple[int, str]]:
    # error: [nullable-mismatch] "(variant: line 8 of fragments)"
    return fetch_all("SELECT id, foo FROM foos WHERE " + where(foo), tuple[int, str])


def total(strict: bool) -> list[tuple[int]]:
    # error: [unknown-column] "(variant: line 14 of fragments)"
    return fetch_all("SELECT " + count(strict=strict) + " FROM foos", tuple[int])


def dotted(strict: bool) -> list[tuple[int]]:
    # error: [unknown-column] "(variant: line 14 of fragments)"
    return fetch_all("SELECT " + fragments.count(strict=strict) + " FROM foos", tuple[int])


def passed(name: str) -> list[tuple[int]]:
    # error: [dynamic-query]
    return fetch_all("SELECT " + fragments.column(name) + " FROM foos", tuple[int])
```
