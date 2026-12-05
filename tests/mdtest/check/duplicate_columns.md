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

## Rows mapped by name

`SELECT *` over a join names both sources. The other checks see the row as the
driver builds it: one `id`, the pet's. A `dict` or `Mapping` row is mapped by name
too, a row matched by position is not checked, and an alias removes the clash.

```python
from collections.abc import Mapping
from dataclasses import dataclass
from datetime import datetime
from typing import Any, NamedTuple, TypedDict

from sqlty import SQL

type Row = dict[str, Any]


class Star(TypedDict):
    id: int
    name: str
    created_at: datetime
    owner_id: int


@dataclass
class Single:
    id: int


class Pair(NamedTuple):
    id: int
    pet_id: int


class Named(TypedDict):
    id: int
    pet_id: int


# error: [duplicate-column] "columns `person.id` and `p.id` are both named `id`, and a row mapped by name keeps only the last: alias one, as in `p.id AS p_id`"
# error: [duplicate-column] "columns `person.created_at` and `p.created_at` are both named `created_at`"
# error: [select-star]
star = SQL[Star]("--sql\nSELECT * FROM person JOIN pet AS p ON p.owner_id = person.id")
# error: [duplicate-column] "columns `person.id`, `p.id` and `p.owner_id AS id` are all named `id`, and a row mapped by name keeps only the last: alias one, as in `p.owner_id AS p_id`"
three = SQL[Single]("--sql\nSELECT person.id, p.id, p.owner_id AS id FROM person JOIN pet AS p ON p.owner_id = person.id")
# error: [duplicate-column] "columns `person.id` and `p.id`"
d = SQL[dict[str, Any]]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
# error: [duplicate-column] "columns `person.id` and `p.id`"
m = SQL[Mapping[str, Any]]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
# error: [duplicate-column] "columns `person.id` and `p.id`"
r = SQL[Row]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
# error: [column-name-mismatch] "Pair.pet_id doesn't match query column 'id'"
by_name = SQL[Pair]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
by_position = SQL[tuple[int, int]]("--sql\nSELECT person.id, p.id FROM person JOIN pet AS p ON p.owner_id = person.id")
aliased = SQL[Named]("--sql\nSELECT person.id, p.id AS pet_id FROM person JOIN pet AS p ON p.owner_id = person.id")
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
