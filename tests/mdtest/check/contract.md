# Check Contract

`check_source` reports stale rewrites and annotations, and compares row types with the query columns.

## `check_source`

### Detects stale rewrite newline

```python
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
q = "--sql\nSELECT 1::INTEGER"
```

### Source without SQL

```python
x = 1
# error:
```

### Stale and matching annotations

`Optional[X]`, `Union[X, None]` and `None | X` are the `X | None` sqlty writes, and `tuple[X, ...]` admits a row of any length.

A name a module imports is the qualified name sqlty infers: `Decimal` after
`from decimal import Decimal` is `decimal.Decimal`, and a fix writes it `Decimal`.

`datetime` fields match their columns imported by name, and `SELECT *` without a schema
is reported.

```python
import decimal as d
from datetime import date as day
from datetime import datetime
from decimal import Decimal
from typing import Literal, NamedTuple, Optional, TypedDict, Union
from uuid import UUID

# error: [inline-sql-comment] ""--sql SELECT ..." treats the query as a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix"
inline = "--sql SELECT 1::INTEGER"
# error: [inline-sql-comment] ""--sql SELECT ..." treats the query as a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix"
wrapped_inline = SQL[tuple[int]]("--sql SELECT 1::INTEGER")

# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
stale = SQL[tuple[str]]("--sql\nSELECT id::INTEGER FROM t")
correct = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM t")

a = SQL[tuple[Optional[int]]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
b = SQL[tuple[Union[int, None]]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
c = SQL[tuple[None | int]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
e = SQL[tuple[Optional[Literal["a", "b"]]]]("--sql\nSELECT NULLIF('a', 'b')")
# error: [narrow-type] "SQL[tuple[Optional[str]]] should be SQL[tuple[int | None]]"
f = SQL[tuple[Optional[str]]]("--sql\nSELECT NULLIF(1::INTEGER, 2)")
# error: [stale-type] "SQL[tuple[int, ...]] should be SQL[tuple[int, int]]"
g = SQL[tuple[int, ...]]("--sql\nSELECT 1::INTEGER, 2::INTEGER")

h = SQL[tuple[Decimal]]("--sql\nSELECT 1::NUMERIC")
i = SQL[tuple[d.Decimal]]("--sql\nSELECT 1::NUMERIC")
j = SQL[tuple[UUID, day | None]]("--sql\nSELECT gen_random_uuid(), NULLIF(CURRENT_DATE, CURRENT_DATE)")
# error: [stale-type] "SQL[tuple[Decimal | None]] should be SQL[tuple[Decimal]]"
k = SQL[tuple[Decimal | None]]("--sql\nSELECT 1::NUMERIC")
# error: [narrow-type] "SQL[tuple[UUID]] should be SQL[tuple[Decimal]]"
l = SQL[tuple[UUID]]("--sql\nSELECT 1::NUMERIC")

class EventAt(TypedDict):
    id: int
    created_at: datetime

m = SQL[EventAt]("--sql\nSELECT id::INTEGER, created_at::TIMESTAMP FROM events")

# error: [select-star-no-schema] "SELECT * used but no schema available"
n = SQL[tuple[str]]("--sql\nselect * FROM users")

class User(NamedTuple):
    user_id: int
    username: str

# error: [column-name-mismatch] "User.user_id doesn't match query column 'id'"
# error: [column-name-mismatch] "User.username doesn't match query column 'name'"
o = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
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

TypedDict, NamedTuple, dataclass and pydantic rows with matching fields give no diagnostics.
A field of `int | None` matches an `int` column. A row type the source does not define
cannot be validated, so it is not reported. The field count and the field types are each
checked. `datetime.datetime`, `date` and `UUID` fields match their columns, imported as a
module attribute or by name.

```python
import datetime
import uuid
from dataclasses import dataclass
from datetime import date
from decimal import Decimal
from typing import NamedTuple, TypedDict
from uuid import UUID

from pydantic import BaseModel
from sqlty import SQL

class OkDict(TypedDict):
    id: int
    name: str

ok_dict = SQL[OkDict]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

class OkTuple(NamedTuple):
    id: int
    name: str

ok_tuple = SQL[OkTuple]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

@dataclass
class Item:
    id: int
    name: str
    price: Decimal

ok_item = SQL[Item]("--sql\nSELECT id::INTEGER, name::TEXT, price::NUMERIC FROM products")

class Account(BaseModel):
    id: int
    name: str

ok_account = SQL[Account]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

class Nullable(TypedDict):
    id: int | None
    name: str

ok_nullable = SQL[Nullable]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

ok_external = SQL[SomeExternalType]("--sql\nSELECT id::INTEGER FROM t")

class Event(TypedDict):
    id: int
    created_at: datetime.datetime

ok_event = SQL[Event]("--sql\nSELECT id::INTEGER, created_at::TIMESTAMP FROM events")

class Token(TypedDict):
    token_id: uuid.UUID

ok_token = SQL[Token]("--sql\nSELECT token_id::UUID FROM tokens")

class Record(TypedDict):
    event_date: date

ok_record = SQL[Record]("--sql\nSELECT event_date::DATE FROM records")

class Named(TypedDict):
    token_id: UUID

ok_named = SQL[Named]("--sql\nSELECT token_id::UUID FROM tokens")

class User(TypedDict):
    id: int
    name: str
    email: str

# error: [column-count-mismatch] "User has 3 fields but query returns 2 columns"
q = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

@dataclass
class Product:
    id: int

# error: [column-count-mismatch] "Product has 1 fields but query returns 2 columns"
product = SQL[Product]("--sql\nSELECT id::INTEGER, name::TEXT FROM products")

class Row(NamedTuple):
    id: int
    name: int

# error: [column-type-mismatch] "Row.name is int but query column 'name' infers str"
row = SQL[Row]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

class UserModel(BaseModel):
    id: int
    name: int

# error: [column-type-mismatch] "UserModel.name is int but query column 'name' infers str"
model = SQL[UserModel]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

## Select star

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
