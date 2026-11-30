# Defaults declared through Annotated metadata

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email VARCHAR(255),
    created_at TIMESTAMP DEFAULT NOW()
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## TypedDict fields with a default
## TypedDict fields with a default

A `Field(default_factory=...)` or `Field(default=...)` in the `Annotated` metadata makes the field
optional, also under a `NotRequired` wrapper. A bare `Field()` keeps the field required.

```python
from typing import Annotated, NotRequired, TypedDict
from pydantic import Field
from sqlty import SQL

class Factory(TypedDict):
    id: int
    name: str
    tags: Annotated[list[str], Field(default_factory=list)]

class Default(TypedDict):
    id: int
    email: Annotated[str, Field(default="")]

class Wrapped(TypedDict):
    id: int
    tags: NotRequired[Annotated[list[str], Field(default_factory=list)]]

class User(TypedDict):
    id: int
    name: Annotated[str, Field(...)]
    email: Annotated[str, Field()]

factory = SQL[Factory]("--sql\nSELECT id, name FROM users")
default = SQL[Default]("--sql\nSELECT id FROM users")
wrapped = SQL[Wrapped]("--sql\nSELECT id FROM users")
# error: [column-count-mismatch] "User has 3 fields but query returns 1 columns"
query = SQL[User]("--sql\nSELECT id FROM users")
```

## Dataclass and Pydantic fields with Annotated defaults

An optional field is still type checked.

```python
from dataclasses import dataclass, field
from typing import Annotated, TypedDict
from pydantic import BaseModel, Field
from sqlty import SQL

@dataclass
class Account:
    id: int
    tags: Annotated[list[str], field(default_factory=list)]

class Profile(BaseModel):
    id: int
    tags: Annotated[list[str], Field(default_factory=list)]

class User(TypedDict):
    id: int
    name: Annotated[int, Field(default=0)]

a = SQL[Account]("--sql\nSELECT id FROM users")
b = SQL[Profile]("--sql\nSELECT id FROM users")
# error: [column-type-mismatch] "User.name is Annotated[int, Field(default=0)] but query column 'name' infers str"
query = SQL[User]("--sql\nSELECT id, name FROM users")
```
