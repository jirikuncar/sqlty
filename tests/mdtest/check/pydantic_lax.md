# Pydantic lax-mode conversions

`schema.sql`:

```sql
CREATE TABLE usage (
    id INTEGER PRIMARY KEY,
    records BIGINT NOT NULL,
    price NUMERIC(10, 2) NOT NULL,
    active INTEGER NOT NULL,
    day DATE NOT NULL,
    ratio DOUBLE PRECISION NOT NULL,
    created TIMESTAMP NOT NULL
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Lax mode accepts conversions Pydantic performs

Pydantic models take `Decimal` for `int`, `int` for `Decimal` and the like. `TypedDict` rows are not
converted, and conversions Pydantic rejects are still reported.

```python
import datetime as dt
from decimal import Decimal
from typing import TypedDict
from pydantic import BaseModel
from sqlty import SQL

class Converted(BaseModel):
    total: int
    price: Decimal
    active: bool
    day: dt.datetime

class Typed(TypedDict):
    total: int

class Rejected(BaseModel):
    total: str

query = SQL[Converted]("--sql\nSELECT sum(records) AS total, id AS price, active, day FROM usage GROUP BY id, active, day")
# error: [column-type-mismatch]
typed = SQL[Typed]("--sql\nSELECT sum(records) AS total FROM usage")
# error: [column-type-mismatch]
rejected = SQL[Rejected]("--sql\nSELECT sum(records) AS total FROM usage")
```

## Each conversion, lax and strict

### Decimal and float to int

```python
from pydantic import BaseModel, ConfigDict
from sqlty import SQL

class Lax(BaseModel):
    value: int

class Strict(BaseModel):
    model_config = ConfigDict(strict=True)
    value: int

lax_decimal = SQL[Lax]("--sql\nSELECT price AS value FROM usage")
# error: [column-type-mismatch] "Strict.value is int but query column 'value' infers decimal.Decimal"
strict_decimal = SQL[Strict]("--sql\nSELECT price AS value FROM usage")
lax_float = SQL[Lax]("--sql\nSELECT ratio AS value FROM usage")
# error: [column-type-mismatch] "Strict.value is int but query column 'value' infers float"
strict_float = SQL[Strict]("--sql\nSELECT ratio AS value FROM usage")
```

### int to Decimal

```python
from decimal import Decimal
from pydantic import BaseModel, ConfigDict
from sqlty import SQL

class Lax(BaseModel):
    value: Decimal

class Strict(BaseModel):
    model_config = ConfigDict(strict=True)
    value: Decimal

lax = SQL[Lax]("--sql\nSELECT id AS value FROM usage")
# error: [column-type-mismatch] "Strict.value is Decimal but query column 'value' infers int"
strict = SQL[Strict]("--sql\nSELECT id AS value FROM usage")
```

### float to Decimal

```python
import decimal
from pydantic import BaseModel, ConfigDict
from sqlty import SQL

class Lax(BaseModel):
    value: decimal.Decimal

class Strict(BaseModel):
    model_config = ConfigDict(strict=True)
    value: decimal.Decimal

lax = SQL[Lax]("--sql\nSELECT ratio AS value FROM usage")
# error: [column-type-mismatch] "Strict.value is decimal.Decimal but query column 'value' infers float"
strict = SQL[Strict]("--sql\nSELECT ratio AS value FROM usage")
```

### int to bool

```python
from pydantic import BaseModel, ConfigDict
from sqlty import SQL

class Lax(BaseModel):
    value: bool

class Strict(BaseModel):
    model_config = ConfigDict(strict=True)
    value: bool

lax = SQL[Lax]("--sql\nSELECT active AS value FROM usage")
# error: [column-type-mismatch] "Strict.value is bool but query column 'value' infers int"
strict = SQL[Strict]("--sql\nSELECT active AS value FROM usage")
```

### Dates and datetimes

A `date` field accepts a `datetime` column in strict mode too: `datetime` is a
subclass of `date`.

```python
import datetime as dt
from datetime import datetime
from pydantic import BaseModel, ConfigDict
from sqlty import SQL

class Lax(BaseModel):
    value: datetime

class Strict(BaseModel):
    model_config = ConfigDict(strict=True)
    value: datetime

class LaxDate(BaseModel):
    value: dt.date

class StrictDate(BaseModel):
    model_config = ConfigDict(strict=True)
    value: dt.date

lax = SQL[Lax]("--sql\nSELECT day AS value FROM usage")
# error: [column-type-mismatch] "Strict.value is datetime but query column 'value' infers datetime.date"
strict = SQL[Strict]("--sql\nSELECT day AS value FROM usage")
lax_date = SQL[LaxDate]("--sql\nSELECT created AS value FROM usage")
strict_date = SQL[StrictDate]("--sql\nSELECT created AS value FROM usage")
```

### list to tuple, set, frozenset and deque

```python
from collections import deque
from pydantic import BaseModel, ConfigDict
from pydantic.dataclasses import dataclass
from sqlty import SQL

class Lax(BaseModel):
    a: tuple[str, ...]
    b: set[str]
    c: frozenset[str]
    d: deque[str]

@dataclass
class LaxData:
    tags: tuple[str, ...]

class Strict(BaseModel):
    model_config = ConfigDict(strict=True)
    tags: tuple[str, ...]

lax = SQL[Lax]("--sql\nSELECT t AS a, t AS b, t AS c, t AS d FROM (SELECT ARRAY['x']::TEXT[] AS t) s")
data = SQL[LaxData]("--sql\nSELECT ARRAY['x']::TEXT[] AS tags")
# error: [column-type-mismatch] "Strict.tags is tuple[str, ...] but query column 'tags' infers list[str]"
strict = SQL[Strict]("--sql\nSELECT ARRAY['x']::TEXT[] AS tags")
```

## Strict forms

A strict model or field reports the conversions that lax mode accepts.

### Strict model and field forms

```python
from typing import Annotated
from pydantic import BaseModel, ConfigDict, Field
from sqlty import SQL

class FromConfigDict(BaseModel):
    model_config = ConfigDict(strict=True)
    total: int

class FromField(BaseModel):
    total: int = Field(strict=True)

class FromKeyword(BaseModel, strict=True):
    total: int

class FromConfig(BaseModel):
    class Config:
        strict = True

    total: int

class FromDict(BaseModel):
    model_config = {"strict": True}
    total: int

class FromAnnotatedField(BaseModel):
    total: Annotated[int, Field(strict=True)]

# error: [column-type-mismatch]
config_dict = SQL[FromConfigDict]("--sql\nSELECT sum(records) AS total FROM usage")
# error: [column-type-mismatch]
field = SQL[FromField]("--sql\nSELECT sum(records) AS total FROM usage")
# error: [column-type-mismatch]
keyword = SQL[FromKeyword]("--sql\nSELECT sum(records) AS total FROM usage")
# error: [column-type-mismatch]
config = SQL[FromConfig]("--sql\nSELECT sum(records) AS total FROM usage")
# error: [column-type-mismatch]
config_dict_literal = SQL[FromDict]("--sql\nSELECT sum(records) AS total FROM usage")
# error: [column-type-mismatch]
annotated_field = SQL[FromAnnotatedField]("--sql\nSELECT sum(records) AS total FROM usage")
```

### `Strict()` in `Annotated`

```python
from typing import Annotated
from pydantic import BaseModel, Strict
from sqlty import SQL

class Usage(BaseModel):
    total: Annotated[int, Strict()]
    active: Annotated[bool, Strict(False)]

# error: [column-type-mismatch] "Usage.total is Annotated[int, Strict()] but query column 'total' infers decimal.Decimal"
query = SQL[Usage]("--sql\nSELECT sum(records) AS total, active FROM usage GROUP BY active")
```

### Strict types and lax metadata

Other metadata stays lax, `Optional` is looked through.

```python
from typing import Annotated, Optional
from annotated_types import Gt
from pydantic import BaseModel, Field, StrictInt, StrictStr
from pydantic.types import StrictFloat
from sqlty import SQL

class Usage(BaseModel):
    total: StrictInt | None = Field(default=None, strict=False)
    peak: Optional[StrictInt]
    limited: Annotated[int, Gt(0)] | None
    ratio: StrictFloat
    name: StrictStr

# error: [column-type-mismatch] "Usage.total is StrictInt but query column 'total' infers decimal.Decimal"
# error: [column-type-mismatch] "Usage.peak is StrictInt but query column 'peak' infers decimal.Decimal"
# error: [column-type-mismatch] "Usage.ratio is StrictFloat but query column 'ratio' infers decimal.Decimal"
# error: [column-type-mismatch] "Usage.name is StrictStr but query column 'name' infers int"
query = SQL[Usage]("--sql\nSELECT sum(records) AS total, sum(records) AS peak, sum(records) AS limited, price AS ratio, id AS name FROM usage GROUP BY price, id")
```

### `StrictBool`

```python
import pydantic
from sqlty import SQL

class Usage(pydantic.BaseModel):
    active: pydantic.StrictBool

# error: [column-type-mismatch] "Usage.active is pydantic.StrictBool but query column 'active' infers int"
query = SQL[Usage]("--sql\nSELECT active FROM usage")
```

### A lax field in a strict model

```python
from pydantic import BaseModel, ConfigDict, Field
from sqlty import SQL

class Usage(BaseModel):
    model_config = ConfigDict(strict=True)
    total: int = Field(strict=False)
    active: bool

# error: [column-type-mismatch] "Usage.active is bool but query column 'active' infers int"
query = SQL[Usage]("--sql\nSELECT sum(records) AS total, active FROM usage GROUP BY active")
```

### Strict members of a union

```python
from typing import Annotated, Union
from pydantic import BaseModel, Strict, StrictInt
from sqlty import SQL

class Usage(BaseModel):
    total: Annotated[int, Strict()] | None
    records: Union[StrictInt, None]

# error: [column-type-mismatch] "Usage.total is Annotated[int, Strict()] but query column 'total' infers decimal.Decimal"
# error: [column-type-mismatch] "Usage.records is Union[StrictInt, None] but query column 'records' infers decimal.Decimal"
query = SQL[Usage]("--sql\nSELECT sum(records) AS total, sum(records) AS records FROM usage")
```

## Pydantic dataclasses

```python
from pydantic import ConfigDict
from pydantic.dataclasses import dataclass
from sqlty import SQL

@dataclass
class Lax:
    total: int

@dataclass(config=ConfigDict(strict=True))
class Strict:
    total: int

@dataclass
class Configured:
    __pydantic_config__ = ConfigDict(strict=True)
    total: int

# error: [nullable-mismatch] "Lax.total is int but query column 'total' can be NULL"
lax = SQL[Lax]("--sql\nSELECT sum(records) AS total FROM usage")
# error: [column-type-mismatch] "Strict.total is int but query column 'total' infers decimal.Decimal"
strict = SQL[Strict]("--sql\nSELECT price AS total FROM usage")
# error: [column-type-mismatch] "Configured.total is int but query column 'total' infers decimal.Decimal"
configured = SQL[Configured]("--sql\nSELECT sum(records) AS total FROM usage")
```

## Other row types are not converted

A nested import does not rebind the module-level `dataclass`.

```python
from dataclasses import dataclass
from typing import NamedTuple
from sqlty import SQL

def convert() -> None:
    from pydantic.dataclasses import dataclass

@dataclass
class Plain:
    total: int

class Tuple(NamedTuple):
    total: int

# error: [column-type-mismatch] "Plain.total is int but query column 'total' infers decimal.Decimal"
plain = SQL[Plain]("--sql\nSELECT sum(records) AS total FROM usage")
# error: [column-type-mismatch] "Tuple.total is int but query column 'total' infers decimal.Decimal"
named = SQL[Tuple]("--sql\nSELECT sum(records) AS total FROM usage")
```

## Rows named in `coerce-row-types`

```toml
[tool.sqlty]
coerce-row-types = ["rows.Usage", "rows.Child", "rows.Pair", "pkg.Day"]
```

`rows.py`:

```python
import datetime
import enum
from dataclasses import dataclass
from typing import NamedTuple
from pydantic import SecretStr

class Level(enum.StrEnum):
    LOW = "low"

@dataclass
class Base:
    total: int
    token: SecretStr

@dataclass
class Child(Base):
    created: datetime.datetime

class Usage(NamedTuple):
    total: int
    level: Level

class Pair(NamedTuple):
    total: int
    active: bool

class Strict(NamedTuple):
    total: int
```

`pkg/__init__.py`:

```python
import datetime
from typing import TypedDict

class Day(TypedDict):
    created: datetime.datetime
```

Each field takes the conversions and inputs of a model, a row not named stays strict, and a coerced
field still rejects what Pydantic does not convert.

```python
from sqlty import SQL
from rows import Base, Child, Pair, Strict, Usage
from pkg import Day

usage = SQL[Usage]("--sql\nSELECT price AS total, 'low'::TEXT AS level FROM usage")
child = SQL[Child]("--sql\nSELECT price AS total, 'x'::TEXT AS token, day AS created FROM usage")
pair = SQL[Pair]("--sql\nSELECT price AS total, active FROM usage")
day = SQL[Day]("--sql\nSELECT day AS created FROM usage")
# error: [column-type-mismatch] "Strict.total is int but query column 'total' infers decimal.Decimal"
strict = SQL[Strict]("--sql\nSELECT price AS total FROM usage")
# error: [column-type-mismatch] "Base.total is int but query column 'total' infers decimal.Decimal"
# error: [column-type-mismatch] "Base.token is SecretStr but query column 'token' infers str"
base = SQL[Base]("--sql\nSELECT price AS total, 'x'::TEXT AS token FROM usage")
# error: [column-type-mismatch] "Usage.total is int but query column 'total' infers str"
rejected = SQL[Usage]("--sql\nSELECT 'x'::TEXT AS total, 'low'::TEXT AS level FROM usage")
```
