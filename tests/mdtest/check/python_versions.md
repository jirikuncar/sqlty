# Python versions

Syntax the `python-version` lacks leaves the module unparsed, as CPython rejects it: its
strings are still checked by line, but no row type is read
(`r[hosts.python.versions]`, syntax row; `r[hosts.python.source.unparsed]`). Each pair
shows the first version that reads the syntax and the one before it.

```toml
[tool.sqlty]
dialect = "postgres"

[tool.sqlty.rules]
unparsed-query = "warn"
```

## Type parameter defaults at 3.13

```toml
[tool.sqlty]
python-version = "3.13"
```

```python
from typing import NamedTuple
from sqlty import SQL

class Row(NamedTuple):
    id: str

# error: [column-type-mismatch] "Row.id is str but query column 'id' infers int"
q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
type Pair[T = int] = tuple[T, T]
```

## Type parameter defaults at 3.12

```toml
[tool.sqlty]
python-version = "3.12"
```

```python
from typing import NamedTuple
from sqlty import SQL

class Row(NamedTuple):
    id: str

q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
type Pair[T = int] = tuple[T, T]
```

## T-strings at 3.14

```toml
[tool.sqlty]
python-version = "3.14"
```

```python
from typing import NamedTuple
from sqlty import SQL

class Row(NamedTuple):
    id: str

# error: [column-type-mismatch] "Row.id is str but query column 'id' infers int"
q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
t = t"{q}"
```

## T-strings at 3.13

```toml
[tool.sqlty]
python-version = "3.13"
```

```python
from typing import NamedTuple
from sqlty import SQL

class Row(NamedTuple):
    id: str

q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
t = t"{q}"
```

## Lazy imports at 3.15

```toml
[tool.sqlty]
python-version = "3.15"
```

```python
from typing import NamedTuple
from sqlty import SQL
lazy import json

class Row(NamedTuple):
    id: str

# error: [column-type-mismatch] "Row.id is str but query column 'id' infers int"
q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
```

## Lazy imports at 3.14

```toml
[tool.sqlty]
python-version = "3.14"
```

```python
from typing import NamedTuple
from sqlty import SQL
lazy import json

class Row(NamedTuple):
    id: str

q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
```

## Unpacking in comprehensions at 3.15

```toml
[tool.sqlty]
python-version = "3.15"
```

```python
from typing import NamedTuple
from sqlty import SQL

class Row(NamedTuple):
    id: str

# error: [column-type-mismatch] "Row.id is str but query column 'id' infers int"
q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
x = [*a for a in b]
```

## Unpacking in comprehensions at 3.14

```toml
[tool.sqlty]
python-version = "3.14"
```

```python
from typing import NamedTuple
from sqlty import SQL

class Row(NamedTuple):
    id: str

q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
x = [*a for a in b]
```

## Unary plus patterns at 3.15

```toml
[tool.sqlty]
python-version = "3.15"
```

```python
from typing import NamedTuple
from sqlty import SQL

class Row(NamedTuple):
    id: str

# error: [column-type-mismatch] "Row.id is str but query column 'id' infers int"
q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
match x:
    case +1:
        pass
```

## Unary plus patterns at 3.14

```toml
[tool.sqlty]
python-version = "3.14"
```

```python
from typing import NamedTuple
from sqlty import SQL

class Row(NamedTuple):
    id: str

q = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [unparsed-query] "found: 2"
s = "--sql\nSELECT 5 IS 2"
match x:
    case +1:
        pass
```
