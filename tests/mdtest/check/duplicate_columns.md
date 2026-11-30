# Duplicate column names

A row mapped by name keeps only the last of the columns that share a name.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE person (id INTEGER PRIMARY KEY, name TEXT NOT NULL, created_at TIMESTAMP NOT NULL);
CREATE TABLE pet (id INTEGER PRIMARY KEY, owner_id INTEGER NOT NULL, created_at TIMESTAMP NOT NULL);
```

## `SELECT *` over a join names both sources

The other checks see the row as the driver builds it: one `id`, the pet's.

```python
from datetime import datetime
from typing import TypedDict

from sqlty import SQL


class Row(TypedDict):
    id: int
    name: str
    created_at: datetime
    owner_id: int


# error: [duplicate-column] "columns `person.id` and `p.id` are both named `id`, and a row mapped by name keeps only the last: alias one, as in `p.id AS p_id`"
# error: [duplicate-column] "columns `person.created_at` and `p.created_at` are both named `created_at`"
# error: [select-star]
q = SQL[Row]("--sql\nSELECT * FROM person JOIN pet AS p ON p.owner_id = person.id")
```

## Three columns, one aliased

```python
from dataclasses import dataclass

from sqlty import SQL


@dataclass
class Row:
    id: int


# error: [duplicate-column] "columns `person.id`, `p.id` and `p.owner_id AS id` are all named `id`, and a row mapped by name keeps only the last: alias one, as in `p.owner_id AS p_id`"
q = SQL[Row]("--sql\nSELECT person.id, p.id, p.owner_id AS id FROM person JOIN pet AS p ON p.owner_id = person.id")
```

## A `dict` or `Mapping` row

```python
from collections.abc import Mapping
from typing import Any

from sqlty import SQL

type Row = dict[str, Any]

# error: [duplicate-column] "columns `person.id` and `p.id`"
q = SQL[dict[str, Any]]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
# error: [duplicate-column] "columns `person.id` and `p.id`"
m = SQL[Mapping[str, Any]]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
# error: [duplicate-column] "columns `person.id` and `p.id`"
r = SQL[Row]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
```

## Rows matched by position are not checked

```python
from typing import NamedTuple

from sqlty import SQL


class Pair(NamedTuple):
    id: int
    pet_id: int


# error: [column-name-mismatch] "Pair.pet_id doesn't match query column 'id'"
q = SQL[Pair]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
t = SQL[tuple[int, int]]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
```

## An alias removes it

```python
from typing import TypedDict

from sqlty import SQL


class Row(TypedDict):
    id: int
    pet_id: int


# error:
q = SQL[Row]("--sql\nSELECT person.id, p.id AS pet_id FROM person JOIN pet AS p ON p.owner_id = person.id")
```

## Ignored

```toml
[tool.sqlty.rules]
duplicate-column = "ignore"
```

```python
from typing import TypedDict

from sqlty import SQL


class Row(TypedDict):
    id: int


# error:
q = SQL[Row]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
```
