# TypedDict Qualifiers and Closed TypedDicts

The TypedDict defined in a Python block is validated against the query it is the row type of.

Qualifiers (`ReadOnly`, `Required`, `NotRequired`) are stripped before
field types are compared. Open TypedDicts match columns by position.
Closed TypedDicts (`closed=True`) and those with `extra_items=T` match by
key: `NotRequired` keys may be absent, extra columns are only allowed with
`extra_items` and must match `T`.
`extra_items=Never` means `closed=True`, and subclasses inherit both from
their bases (PEP 728). Key-set violations are `typeddict-key-mismatch`.

## Qualifiers

`ReadOnly`, `Required` and `NotRequired` are stripped, and a `NotRequired` key may be absent from an open TypedDict.

```python
from typing import ReadOnly, TypedDict
from sqlty import SQL

class User(TypedDict):
    id: ReadOnly[int]
    name: ReadOnly[str | None]

q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

```python
from typing import ReadOnly, TypedDict
from sqlty import SQL

class User(TypedDict):
    id: ReadOnly[str]

# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
q = SQL[User]("--sql\nSELECT id::INTEGER FROM users")
```

```python
import typing
from typing import NotRequired as Opt
from sqlty import SQL

class User(typing.TypedDict, total=False):
    id: typing.Required[typing.ReadOnly[int]]
    name: Opt[typing.ReadOnly[str]]

q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

```python
from typing import NotRequired, TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int
    name: NotRequired[str]

q = SQL[User]("--sql\nSELECT id::INTEGER FROM users")
# error:
```

## Closed TypedDicts

A closed TypedDict matches columns by key.

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict, closed=True):
    id: int
    name: str

q = SQL[User]("--sql\nSELECT name::TEXT, id::INTEGER FROM users")
# error:
```

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict, closed=True):
    id: int
    name: str

# error: [column-count-mismatch] "User has 2 fields but query returns 3 columns"
q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT, email::TEXT FROM users")
```

```python
from typing import NotRequired, TypedDict
from sqlty import SQL

class User(TypedDict, closed=True):
    id: int
    email: NotRequired[str]

q = SQL[User]("--sql\nSELECT id::INTEGER FROM users")
# error:
```

```python
from typing import NotRequired, TypedDict
from sqlty import SQL

class User(TypedDict, closed=True):
    id: int
    email: NotRequired[str]

# error: [typeddict-key-mismatch] "User has no key for query column 'name'"
q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

```python
from typing import NotRequired, TypedDict
from sqlty import SQL

class User(TypedDict, closed=True):
    id: int
    name: str
    email: NotRequired[str]

# error: [typeddict-key-mismatch] "User.name is required but missing from query"
q = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
```

## `extra_items`

Extra columns must match the `extra_items` type, and `Never` or `NoReturn` closes the TypedDict.

```python
from typing import ReadOnly, TypedDict
from sqlty import SQL

class Metrics(TypedDict, extra_items=ReadOnly[int]):
    day: str

q = SQL[Metrics]("--sql\nSELECT day::TEXT, views::INTEGER, clicks::INTEGER FROM stats")
# error:
```

```python
from typing import TypedDict
from sqlty import SQL

class Metrics(TypedDict, extra_items=int):
    day: str

# error: [column-type-mismatch] "Metrics.ratio is extra_items int but query column 'ratio' infers float"
q = SQL[Metrics]("--sql\nSELECT day::TEXT, ratio::FLOAT FROM stats")
```

```python
from typing import TypedDict
from sqlty import SQL

class Metrics(TypedDict, extra_items=int):
    day: str

# error: [typeddict-key-mismatch] "Metrics.day is required but missing from query"
q = SQL[Metrics]("--sql\nSELECT views::INTEGER FROM stats")
```

```python
from typing import Never, TypedDict
from sqlty import SQL

class User(TypedDict, extra_items=Never):
    id: int

# error: [column-count-mismatch] "User has 1 fields but query returns 2 columns"
q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

```python
import typing
from sqlty import SQL

class User(typing.TypedDict, extra_items=typing.NoReturn):
    id: int
    name: typing.NotRequired[str]

# error: [typeddict-key-mismatch] "User has no key for query column 'email'"
q = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
```

## Subclasses

A subclass inherits the keys and the openness of its base.

Subclasses may not add keys to a closed base, but may make a `ReadOnly`
key required.

```python
from typing import NotRequired, ReadOnly, TypedDict
from sqlty import SQL

class Base(TypedDict, closed=True):
    id: int
    note: NotRequired[ReadOnly[str]]

class User(Base):
    note: ReadOnly[str]

# error: [typeddict-key-mismatch] "User has no key for query column 'email'"
# error: [typeddict-key-mismatch] "User.note is required but missing from query"
q = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
```

```python
from typing import NotRequired, TypedDict
from sqlty import SQL

class Base(TypedDict, closed=True):
    id: int
    name: NotRequired[str]

class User(Base):
    pass

# error: [typeddict-key-mismatch] "User.id is required but missing from query"
q = SQL[User]("--sql\nSELECT name::TEXT FROM users")
```

```python
from typing import ReadOnly, TypedDict
from sqlty import SQL

class Base(TypedDict, extra_items=ReadOnly[str]):
    id: int

class User(Base, closed=True):
    name: str

# error: [typeddict-key-mismatch] "User has no key for query column 'email'"
# error: [typeddict-key-mismatch] "User.name is required but missing from query"
q = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
```

```python
from typing import TypedDict
from sqlty import SQL

class Base(TypedDict, extra_items=int):
    day: str

class Metrics(Base):
    pass

# error: [column-type-mismatch] "Metrics.ratio is extra_items int but query column 'ratio' infers float"
q = SQL[Metrics]("--sql\nSELECT day::TEXT, ratio::FLOAT FROM stats")
```

```python
from typing import TypedDict
from sqlty import SQL

class Base(TypedDict):
    id: int

class User(Base):
    name: str

# error: [typeddict-key-mismatch] "User has no key for query column 'email'"
# error: [typeddict-key-mismatch] "User.name is required but missing from query"
q = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
```

## Without runtime resolution

An import that cannot be resolved forces the AST fallback, which reads the same rules.

```python
import typing as t
import not_installed
from sqlty import SQL

class User(t.TypedDict):
    id: t.ReadOnly[int]
    name: t.NotRequired[t.ReadOnly[str]]

q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

```python
import not_installed
from typing import TypedDict
from sqlty import SQL

class Metrics(TypedDict, extra_items=int):
    day: str

# error: [column-type-mismatch] "Metrics.ratio is extra_items int but query column 'ratio' infers float"
q = SQL[Metrics]("--sql\nSELECT day::TEXT, ratio::FLOAT FROM stats")
```

```python
import not_installed
from typing import Never as Nothing, NotRequired, TypedDict
from sqlty import SQL

class User(TypedDict, extra_items=Nothing):
    id: int
    name: NotRequired[str]

# error: [typeddict-key-mismatch] "User has no key for query column 'email'"
q = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
```

```python
import not_installed
from typing import NotRequired, TypedDict
from sqlty import SQL

class Base(TypedDict, closed=True):
    id: int
    name: NotRequired[str]

class Middle(Base):
    pass

class User(Middle):
    pass

# error: [typeddict-key-mismatch] "User has no key for query column 'email'"
# error: [typeddict-key-mismatch] "User.id is required but missing from query"
q = SQL[User]("--sql\nSELECT name::TEXT, email::TEXT FROM users")
```

## typeddict-key-mismatch is configurable

```toml
[tool.sqlty.rules]
typeddict-key-mismatch = "ignore"
```

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict, closed=True):
    id: int
    name: str

q = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
# error:
```
