# t-string queries

A t-string ([PEP 750](https://peps.python.org/pep-0750/)) whose fields are plain
values is a query with parameters: `rewrite` wraps it as `SQLTemplate[T]`, and
`strip` unwraps it.

T-strings parse from Python 3.14 (`r[hosts.python.versions]`, syntax row), so the file is read at 3.14.

```toml
[tool.sqlty]
python-version = "3.14"
```

## Rewrite

```python
user_id = 1
q = t"--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id = {user_id} AND name LIKE 'a%'"
# rewritten-file: from sqlty import SQLTemplate
# rewritten-file: user_id = 1
# rewritten-file: q = SQLTemplate[tuple[int, str]](t"--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id = {user_id} AND name LIKE 'a%'")
```

## Braces, expressions and triple quotes

Doubled braces are text, and a field may hold any expression.

```python
ids = [1, 2]
q = t"""--sql
SELECT id::INTEGER, '{{}}'::JSONB AS empty
FROM users
WHERE id = ANY({ids[:1]}) AND name = {"a" if ids else "b"}"""
# rewritten-file: import typing
# rewritten-file: from sqlty import SQLTemplate
# rewritten-file: ids = [1, 2]
# rewritten-file: q = SQLTemplate[tuple[int, typing.Any]](t"""--sql
# rewritten-file: SELECT id::INTEGER, '{{}}'::JSONB AS empty
# rewritten-file: FROM users
# rewritten-file: WHERE id = ANY({ids[:1]}) AND name = {"a" if ids else "b"}""")
```

## Module import style

```toml
[tool.sqlty]
import-style = "import sqlty"
```

```python
q = t"--sql\nSELECT 1::INTEGER AS n"
r = "--sql\nSELECT 'x'::TEXT AS s"
# rewritten-file: import sqlty
# rewritten-file: q = sqlty.SQLTemplate[tuple[int]](t"--sql\nSELECT 1::INTEGER AS n")
# rewritten-file: r = sqlty.SQL[tuple[str]]("--sql\nSELECT 'x'::TEXT AS s")
```

## Fields that exclude `None`

`rewrite` writes the type `check` accepts ([check](../check/templates.md)), so a field is
non-null when its annotation or value is, a name imported from a checked module included.

`ids.py`:

```python
from typing import NewType

UserId = NewType("UserId", int)
```

```python
from ids import UserId

def fetch(user_id: UserId, n: int | None, unknown) -> None:
    t"--sql\nSELECT {user_id}::int AS id"
    t"--sql\nSELECT {n}::int AS n, {unknown}::int AS m"
# rewritten: from ids import UserId
# rewritten:
# rewritten: def fetch(user_id: UserId, n: int | None, unknown) -> None:
# rewritten:     SQLTemplate[tuple[int]](t"--sql\nSELECT {user_id}::int AS id")
# rewritten:     SQLTemplate[tuple[int | None, int | None]](t"--sql\nSELECT {n}::int AS n, {unknown}::int AS m")
```
