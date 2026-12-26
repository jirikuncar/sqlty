# Aliases and NewTypes as tuple items

An item of `SQL[tuple[...]]` that names an alias or a `NewType` is compared with its column as
what the name stands for, so typed ids can be adopted by hand.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    customer_id INTEGER NOT NULL,
    parent_id INTEGER,
    code TEXT NOT NULL,
    created_at TIMESTAMP NOT NULL
);
```

`app/ids.py`:

```python
from typing import NewType

OrderId = NewType("OrderId", int)
CustomerId = NewType("CustomerId", int)
```

## Names that fit

Without a `[types]` entry for the column, any `NewType` over the inferred type fits, so two ids
in the wrong order are accepted, as they are in a row class.

```python
from datetime import datetime
from typing import NewType, Optional

from app import ids
from app.ids import CustomerId, OrderId
from sqlty import SQL

Rush = NewType("Rush", OrderId)
Stamp = NewType("Stamp", datetime)
type Id = OrderId
Number = int
MaybeId = OrderId | None

# error:
a = SQL[tuple[OrderId, CustomerId]]("--sql\nSELECT id, customer_id FROM orders")
b = SQL[tuple[ids.OrderId]]("--sql\nSELECT id FROM orders")
c = SQL[tuple[Rush, Stamp]]("--sql\nSELECT id, created_at FROM orders")
d = SQL[tuple[Id, Number]]("--sql\nSELECT id, customer_id FROM orders")
e = SQL[tuple[OrderId | None]]("--sql\nSELECT parent_id FROM orders")
f = SQL[tuple[Optional[OrderId]]]("--sql\nSELECT parent_id FROM orders")
g = SQL[tuple[MaybeId]]("--sql\nSELECT parent_id FROM orders")
h = SQL[tuple[CustomerId, OrderId]]("--sql\nSELECT id, customer_id FROM orders")
```

## Names that do not fit

A class is not what it derives from: the driver returns an `int`, not a `Serial`.

```python
from typing import NewType

from elsewhere import FarId
from sqlty import SQL

Code = NewType("Code", str)
Ratio = NewType("Ratio", float)
Twice = NewType("Twice", int)
Twice = NewType("Twice", str)

class Serial(int): ...

# error: [narrow-type] "SQL[tuple[Code]] should be SQL[tuple[int]]"
a = SQL[tuple[Code]]("--sql\nSELECT id FROM orders")
# error: [narrow-type] "SQL[tuple[Ratio]] should be SQL[tuple[int]]"
b = SQL[tuple[Ratio]]("--sql\nSELECT id FROM orders")
# error: [narrow-type] "SQL[tuple[Twice]] should be SQL[tuple[int]]"
c = SQL[tuple[Twice]]("--sql\nSELECT id FROM orders")
# error: [narrow-type] "SQL[tuple[Serial]] should be SQL[tuple[int]]"
d = SQL[tuple[Serial]]("--sql\nSELECT id FROM orders")
# error: [narrow-type] "SQL[tuple[FarId]] should be SQL[tuple[int]]"
e = SQL[tuple[FarId]]("--sql\nSELECT id FROM orders")

def local():
    Code = NewType("Code", int)
    # error: [narrow-type] "SQL[tuple[Code]] should be SQL[tuple[int]]"
    return SQL[tuple[Code]]("--sql\nSELECT id FROM orders")
```

## A fix keeps the names that fit

```python
from app.ids import CustomerId, OrderId
from sqlty import SQL

MaybeId = OrderId | None

# error: [narrow-type] "SQL[tuple[OrderId, int]] should be SQL[tuple[OrderId, str]]"
a = SQL[tuple[OrderId, int]]("--sql\nSELECT id, code FROM orders")
# error: [narrow-type] "SQL[tuple[OrderId]] should be SQL[tuple[OrderId | None]]"
b = SQL[tuple[OrderId]]("--sql\nSELECT parent_id FROM orders")
# error: [stale-type] "SQL[tuple[CustomerId | None]] should be SQL[tuple[CustomerId]]"
c = SQL[tuple[CustomerId | None]]("--sql\nSELECT customer_id FROM orders")
# error: [stale-type] "SQL[tuple[MaybeId]] should be SQL[tuple[int]]"
d = SQL[tuple[MaybeId]]("--sql\nSELECT id FROM orders")
# error: [narrow-type] "SQL[tuple[OrderId]] should be SQL[tuple[int, int]]"
e = SQL[tuple[OrderId]]("--sql\nSELECT id, customer_id FROM orders")
```

```python
from app.ids import CustomerId, OrderId
from sqlty import SQL

a = SQL[tuple[OrderId, int]]("--sql\nSELECT id, code FROM orders")
b = SQL[tuple[OrderId]]("--sql\nSELECT parent_id FROM orders")
c = SQL[tuple[CustomerId | None]]("--sql\nSELECT customer_id FROM orders")
# fixed: from app.ids import CustomerId, OrderId
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL[tuple[OrderId, str]]("--sql\nSELECT id, code FROM orders")
# fixed: b = SQL[tuple[OrderId | None]]("--sql\nSELECT parent_id FROM orders")
# fixed: c = SQL[tuple[CustomerId]]("--sql\nSELECT customer_id FROM orders")
```

## Columns with a type of their own

With `[types]` the column's own id is inferred, so another `NewType` over `int` no longer fits.

```toml
[tool.sqlty.types]
"orders.id" = "app.ids.OrderId"
"orders.customer_id" = "app.ids.CustomerId"
```

```python
from typing import NewType

from app.ids import CustomerId, OrderId
from sqlty import SQL

Rush = NewType("Rush", OrderId)

a = SQL[tuple[OrderId, CustomerId]]("--sql\nSELECT id, customer_id FROM orders")
b = SQL[tuple[Rush]]("--sql\nSELECT id FROM orders")
# error: [narrow-type] "SQL[tuple[CustomerId, OrderId]] should be SQL[tuple[OrderId, CustomerId]]"
c = SQL[tuple[CustomerId, OrderId]]("--sql\nSELECT id, customer_id FROM orders")
# error: [narrow-type] "SQL[tuple[int]] should be SQL[tuple[OrderId]]"
d = SQL[tuple[int]]("--sql\nSELECT id FROM orders")
```
