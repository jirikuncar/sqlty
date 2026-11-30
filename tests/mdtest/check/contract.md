# Check Contract

`check_source` reports stale rewrites and annotations, and compares row types with the query columns.

## `check_source`

### Detects stale rewrite space

```python
# error: [inline-sql-comment] ""--sql SELECT ..." treats the query as a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix"
q = "--sql SELECT 1::INTEGER"
```

### Detects stale rewrite newline

```python
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
q = "--sql\nSELECT 1::INTEGER"
```

### Clean source no stale rewrite

```python
q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
# error:
```

### Detects stale type

```python
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
q = SQL[tuple[str]]("--sql\nSELECT id::INTEGER FROM t")
```

### Correct type no stale

```python
q = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM t")
# error:
```

### Any spelling of a union

`Optional[X]`, `Union[X, None]` and `None | X` are the `X | None` sqlty writes, and `tuple[X, ...]` admits a row of any length.

```python
from typing import Literal, Optional, Union

a = SQL[tuple[Optional[int]]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
b = SQL[tuple[Union[int, None]]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
c = SQL[tuple[None | int]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
e = SQL[tuple[Optional[Literal["a", "b"]]]]("--sql\nSELECT NULLIF('a', 'b')")
# error:
```

```python
from typing import Optional

# error: [narrow-type] "SQL[tuple[Optional[str]]] should be SQL[tuple[int | None]]"
a = SQL[tuple[Optional[str]]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
# error: [stale-type] "SQL[tuple[int, ...]] should be SQL[tuple[int, int]]"
b = SQL[tuple[int, ...]]("--sql\nSELECT 1::INTEGER, 2::INTEGER")
```

### Imported names

A name a module imports is the qualified name sqlty infers: `Decimal` after
`from decimal import Decimal` is `decimal.Decimal`, and a fix writes it `Decimal`.

```python
import decimal as d
from datetime import date as day
from decimal import Decimal
from uuid import UUID

a = SQL[tuple[Decimal]]("--sql\nSELECT 1::NUMERIC")
b = SQL[tuple[d.Decimal]]("--sql\nSELECT 1::NUMERIC")
c = SQL[tuple[UUID, day | None]]("--sql\nSELECT gen_random_uuid(), NULLIF(CURRENT_DATE, CURRENT_DATE)")
# error:
```

```python
from decimal import Decimal
from uuid import UUID

# error: [stale-type] "SQL[tuple[Decimal | None]] should be SQL[tuple[Decimal]]"
a = SQL[tuple[Decimal | None]]("--sql\nSELECT 1::NUMERIC")
# error: [narrow-type] "SQL[tuple[UUID]] should be SQL[tuple[Decimal]]"
b = SQL[tuple[UUID]]("--sql\nSELECT 1::NUMERIC")
```

```python
from decimal import Decimal

a = SQL[tuple[Decimal | None]]("--sql\nSELECT 1::NUMERIC")
# fixed: from decimal import Decimal
# fixed:
# fixed: a = SQL[tuple[Decimal]]("--sql\nSELECT 1::NUMERIC")
```

### Rule override ignore

```toml
[tool.sqlty]
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

```python
# error: [inline-sql-comment] ""--sql SELECT ..." treats the query as a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix"
q = "--sql SELECT 1::INTEGER"
```

### Source without SQL

```python
x = 1
# error:
```

### Detects --sql<space> even inside SQL[T](...)

```python
# error: [inline-sql-comment] ""--sql SELECT ..." treats the query as a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix"
q = SQL[tuple[int]]("--sql SELECT 1::INTEGER")
```

### Rule can be disabled via overrides

```toml
[tool.sqlty]
[tool.sqlty.rules]
inline-sql-comment = "ignore"
```

```python
# error:
q = "--sql SELECT 1::INTEGER"
```

## Untyped sentinel

### Check untyped now inferable

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER NOT NULL);
```

```python
# error: [untyped-query] "SQL[UNTYPED] can now be SQL[tuple[int]]; run sqlty check --fix"
q = SQL[UNTYPED]("--sql\nSELECT id FROM users")
```

## User types

A `SQL[Row]` annotation is compared with the query columns for each kind of row class.

### Matching fields

TypedDict, NamedTuple, dataclass and pydantic rows with matching fields give no diagnostics.

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int
    name: str

q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

```python
from typing import NamedTuple
from sqlty import SQL

class UserRow(NamedTuple):
    id: int
    name: str

q = SQL[UserRow]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

```python
from dataclasses import dataclass
from decimal import Decimal
from sqlty import SQL

@dataclass
class Product:
    id: int
    name: str
    price: Decimal

q = SQL[Product]("--sql\nSELECT id::INTEGER, name::TEXT, price::NUMERIC FROM products")
# error:
```

```python
from pydantic import BaseModel
from sqlty import SQL

class UserModel(BaseModel):
    id: int
    name: str

q = SQL[UserModel]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

A field of `int | None` matches an `int` column.

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int | None
    name: str

q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

A row type the source does not define cannot be validated, so it is not reported.

```python
q = SQL[SomeExternalType]("--sql\nSELECT id::INTEGER FROM t")
# error:
```

### Mismatches

The field count, the field names and the field types are each checked.

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: int
    name: str
    email: str

# error: [column-count-mismatch] "User has 3 fields but query returns 2 columns"
q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

```python
from dataclasses import dataclass
from sqlty import SQL

@dataclass
class Product:
    id: int

# error: [column-count-mismatch] "Product has 1 fields but query returns 2 columns"
q = SQL[Product]("--sql\nSELECT id::INTEGER, name::TEXT FROM products")
```

```python
from typing import NamedTuple
from sqlty import SQL

class User(NamedTuple):
    user_id: int
    username: str

# error: [column-name-mismatch] "User.user_id doesn't match query column 'id'"
# error: [column-name-mismatch] "User.username doesn't match query column 'name'"
q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

```python
from typing import NamedTuple
from sqlty import SQL

class Row(NamedTuple):
    id: int
    name: int

# error: [column-type-mismatch] "Row.name is int but query column 'name' infers str"
q = SQL[Row]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

```python
from pydantic import BaseModel
from sqlty import SQL

class UserModel(BaseModel):
    id: int
    name: int

# error: [column-type-mismatch] "UserModel.name is int but query column 'name' infers str"
q = SQL[UserModel]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

### Standard-library types

`datetime.datetime`, `datetime`, `date` and `UUID` fields match their columns, imported as a module attribute or by name.

```python
import datetime
from typing import TypedDict
from sqlty import SQL

class Event(TypedDict):
    id: int
    created_at: datetime.datetime

q = SQL[Event]("--sql\nSELECT id::INTEGER, created_at::TIMESTAMP FROM events")
# error:
```

```python
import uuid
from typing import TypedDict
from sqlty import SQL

class Token(TypedDict):
    token_id: uuid.UUID

q = SQL[Token]("--sql\nSELECT token_id::UUID FROM tokens")
# error:
```

```python
from datetime import datetime
from typing import TypedDict
from sqlty import SQL

class Event(TypedDict):
    id: int
    created_at: datetime

q = SQL[Event]("--sql\nSELECT id::INTEGER, created_at::TIMESTAMP FROM events")
# error:
```

```python
from datetime import date
from typing import TypedDict
from sqlty import SQL

class Record(TypedDict):
    event_date: date

q = SQL[Record]("--sql\nSELECT event_date::DATE FROM records")
# error:
```

```python
from uuid import UUID
from typing import TypedDict
from sqlty import SQL

class Token(TypedDict):
    token_id: UUID

q = SQL[Token]("--sql\nSELECT token_id::UUID FROM tokens")
# error:
```

## Select star

### Without a schema

```python
# error: [select-star-no-schema] "SELECT * used but no schema available"
q = SQL[tuple[str]]("--sql\nselect * FROM users")
```

### With a schema

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT NOT NULL);
```

```python
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
# error: [select-star] "SELECT * used — expand to explicit column list"
q = SQL[tuple[str]]("--sql\nselect * FROM users")
```

## Closed TypedDict key sets

A key-set violation of a closed TypedDict is an error, also when the rule is set to `warn`.

### Default severity

```python
from typing import TypedDict
from sqlty import SQL
class User(TypedDict, closed=True):
    id: int
    name: str
# error: [typeddict-key-mismatch] "User has no key for query column 'email'"
# error: [typeddict-key-mismatch] "User.name is required but missing from query"
q = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
```

### Rule set to warn

```toml
[tool.sqlty]
[tool.sqlty.rules]
typeddict-key-mismatch = "warn"
```

```python
from typing import TypedDict
from sqlty import SQL
class User(TypedDict, closed=True):
    id: int
    name: str
# error: [typeddict-key-mismatch] "User has no key for query column 'email'"
# error: [typeddict-key-mismatch] "User.name is required but missing from query"
q = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
```
