# Field types resolve one by one

A row type field whose annotation cannot be resolved is unknown and never
reported. Resolving one field does not depend on the others, nor on every
import of the file being available.

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email VARCHAR(255),
    created_at TIMESTAMP NOT NULL DEFAULT NOW()
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Annotations that are unknown stay silent

With `from __future__ import annotations`:

```python
from __future__ import annotations

from datetime import datetime
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int
    created_at: datetime

# error:
query = SQL[User]("--sql\nSELECT id, created_at FROM users")
```

An import that cannot be resolved, in a TypedDict and in a dataclass, next to
a type alias and a `type` statement from the same module:

```python
from dataclasses import dataclass
from datetime import datetime
from typing import TypedDict
from myapp.ids import UserId
from sqlty import SQL

UserName = str
type UserLabel = str

class Row(TypedDict):
    id: UserId
    created_at: datetime

@dataclass
class Data:
    id: UserId
    created_at: datetime

class Aliased(TypedDict):
    id: int
    name: UserName | None

class Typed(TypedDict):
    id: int
    name: UserLabel

# error:
a = SQL[Row]("--sql\nSELECT id, created_at FROM users")
b = SQL[Data]("--sql\nSELECT id, created_at FROM users")
c = SQL[Aliased]("--sql\nSELECT id, name FROM users")
d = SQL[Typed]("--sql\nSELECT id, name FROM users")
```

## A resolved field is still checked next to an unresolved one

```python
from typing import TypedDict
from myapp.ids import UserId
from sqlty import SQL

class User(TypedDict):
    id: UserId
    name: int

# error: [column-type-mismatch] "User.name is int but query column 'name' infers str"
query = SQL[User]("--sql\nSELECT id, name FROM users")
```
