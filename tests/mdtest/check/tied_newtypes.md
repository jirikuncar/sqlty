# NewTypes tied to a column

An entry of `[types]` ties a `NewType` to one column. Only that column and the foreign keys to
it take the type.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.types]
"customers.id" = "app.ids.CustomerId"
```

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY);
CREATE TABLE products (id INTEGER PRIMARY KEY);
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    customer_id INTEGER NOT NULL REFERENCES customers,
    referrer_id INTEGER REFERENCES customers
);
```

`app/ids.py`:

```python
from typing import NewType

CustomerId = NewType("CustomerId", int)
```

`app/api.py`:

```python
from app.ids import CustomerId
```

## Tuples

`OrderId` has no entry, so no column takes it.

```python
from typing import NewType, Optional

from app import ids
from app.api import CustomerId as Buyer
from app.ids import CustomerId
from sqlty import SQL

OrderId = NewType("OrderId", int)
type Customer = CustomerId

a = SQL[tuple[CustomerId]]("--sql\nSELECT id FROM customers")
b = SQL[tuple[int, CustomerId]]("--sql\nSELECT id, customer_id FROM orders")
c = SQL[tuple[Optional[CustomerId]]]("--sql\nSELECT referrer_id FROM orders")
d = SQL[tuple[ids.CustomerId]]("--sql\nSELECT id FROM customers")
e = SQL[tuple[Buyer]]("--sql\nSELECT id FROM customers")
f = SQL[tuple[Customer]]("--sql\nSELECT id FROM customers")
# error: [narrow-type] "SQL[tuple[CustomerId]] should be SQL[tuple[int]]"
g = SQL[tuple[CustomerId]]("--sql\nSELECT id FROM products")
# error: [narrow-type] "SQL[tuple[CustomerId, int]] should be SQL[tuple[int, CustomerId]]"
h = SQL[tuple[CustomerId, int]]("--sql\nSELECT id, customer_id FROM orders")
# error: [narrow-type] "SQL[tuple[int]] should be SQL[tuple[CustomerId]]"
i = SQL[tuple[int]]("--sql\nSELECT customer_id FROM orders")
# error: [narrow-type] "SQL[tuple[OrderId]] should be SQL[tuple[int]]"
j = SQL[tuple[OrderId]]("--sql\nSELECT id FROM orders")
# error: [narrow-type] "SQL[tuple[OrderId]] should be SQL[tuple[CustomerId]]"
k = SQL[tuple[OrderId]]("--sql\nSELECT id FROM customers")
# error: [narrow-type] "SQL[tuple[CustomerId]] should be SQL[tuple[int]]"
l = SQL[tuple[CustomerId]]("--sql\nSELECT count(id) FROM customers")
```

A fix writes the type of the key.

```python
from app.ids import CustomerId
from sqlty import SQL

a = SQL[tuple[int, int]]("--sql\nSELECT id, customer_id FROM orders")
# fixed: from app.ids import CustomerId
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL[tuple[int, CustomerId]]("--sql\nSELECT id, customer_id FROM orders")
```

## Row classes

A tied `NewType` is told from its supertype. A plain `int` field takes the id, as a type
checker lets it, a `str` one does not, and `OrderId`, which no entry names, fits any `int`.

```python
from typing import NamedTuple, NewType

from app.ids import CustomerId
from sqlty import SQL

OrderId = NewType("OrderId", int)

class Customer(NamedTuple):
    id: CustomerId

class Order(NamedTuple):
    id: OrderId

class Plain(NamedTuple):
    id: int

class Text(NamedTuple):
    id: str

type Pair = tuple[int, CustomerId]

a = SQL[Customer]("--sql\nSELECT id FROM customers")
b = SQL[Customer]("--sql\nSELECT customer_id AS id FROM orders")
c = SQL[Order]("--sql\nSELECT id FROM orders")
d = SQL[Plain]("--sql\nSELECT id FROM customers")
e = SQL[Pair]("--sql\nSELECT id, customer_id FROM orders")
# error: [column-type-mismatch] "Customer.id is CustomerId but query column 'id' infers int"
f = SQL[Customer]("--sql\nSELECT id FROM products")
# error: [column-type-mismatch] "Order.id is OrderId but query column 'id' infers app.ids.CustomerId"
g = SQL[Order]("--sql\nSELECT id FROM customers")
# error: [column-type-mismatch] "Text.id is str but query column 'id' infers app.ids.CustomerId"
h = SQL[Text]("--sql\nSELECT id FROM customers")
# error: [column-type-mismatch] "Pair item 1 is CustomerId but query column 'id' infers int"
i = SQL[Pair]("--sql\nSELECT customer_id::INTEGER, id FROM orders")
```

## Arguments

An argument for a tied column is checked as for its supertype.

```python
from typing import Annotated, LiteralString

from app.ids import CustomerId
from sqlty import SQL

def fetch[T](query: Annotated[LiteralString, SQL], params: tuple[object, ...], form: type[T], /) -> list[T]: ...

def run(plain: int, tied: CustomerId, raw: bytes) -> None:
    fetch("SELECT id FROM orders WHERE customer_id = %s", (plain,), int)
    fetch("SELECT id FROM orders WHERE customer_id = %s", (tied,), int)
    # error: [param-type-mismatch] "parameter 1 expects app.ids.CustomerId, got bytes"
    fetch("SELECT id FROM orders WHERE customer_id = %s", (raw,), int)
```

## In the module that defines the type

`app/keys.py`:

```python
from typing import NewType
from sqlty import SQL

ProductId = NewType("ProductId", int)

a = SQL[tuple[ProductId]]("--sql\nSELECT id FROM products")
# error: [narrow-type] "SQL[tuple[int]] should be SQL[tuple[ProductId]]"
b = SQL[tuple[int]]("--sql\nSELECT id FROM products")
```

```toml
[tool.sqlty.types]
"products.id" = "app.keys.ProductId"
```
