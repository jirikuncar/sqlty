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

The path is the same under any import, a plain one of another module included.

```python
import app.api
import app.ids
from app.api import CustomerId
from sqlty import SQL

a = SQL[tuple[CustomerId]]("--sql\nSELECT id FROM customers")
b = SQL[tuple[app.ids.CustomerId]]("--sql\nSELECT id FROM customers")
c = SQL[tuple[app.api.CustomerId]]("--sql\nSELECT id FROM customers")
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
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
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

## Several entries, one through a re-export

`vips.id` has an entry of its own, so it keeps `VipId` although it references `customers`. A
`VipId` is a `CustomerId`, but not the reverse.

`app/keys.py`:

```python
from typing import NewType

from app.ids import CustomerId

VipId = NewType("VipId", CustomerId)
Email = NewType("Email", str)

class Name(str): ...
```

`app/public.py`:

```python
from app.keys import Email as Address
```

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY, email TEXT, name TEXT);
CREATE TABLE vips (id INTEGER PRIMARY KEY REFERENCES customers, email TEXT NOT NULL);
CREATE TABLE contacts (
    kind TEXT NOT NULL,
    email TEXT,
    vip_id INTEGER REFERENCES vips,
    CHECK ((kind = 'email' AND email IS NOT NULL AND vip_id IS NULL)
        OR (kind = 'vip' AND email IS NULL AND vip_id IS NOT NULL))
);
```

```toml
[tool.sqlty.types]
"contacts.email" = "app.public.Address"
"vips.id" = "app.keys.VipId"
"customers.email" = "app.public.Address"
"customers.name" = "app.keys.Name"
"vips.email" = "app.keys.Email"
```

```python
from typing import Literal, NamedTuple, NewType

from app.ids import CustomerId
from app.keys import Email, Name, VipId
from sqlty import SQL

Local = NewType("Local", CustomerId)

class Customer(NamedTuple):
    id: CustomerId
    email: Email | None

class Vip(NamedTuple):
    id: VipId
    email: Email

class Either(NamedTuple):
    id: VipId | str

class Sub(NamedTuple):
    id: Local

class Named(NamedTuple):
    name: Name | None

a = SQL[tuple[VipId, Email]]("--sql\nSELECT id, email FROM vips")
b = SQL[tuple[Email | None]]("--sql\nSELECT email FROM customers")
c = SQL[Customer]("--sql\nSELECT id, email FROM customers")
d = SQL[Customer]("--sql\nSELECT id, email FROM vips")
e = SQL[Vip]("--sql\nSELECT id, email FROM vips")
f = SQL[Either]("--sql\nSELECT name AS id FROM customers WHERE name IS NOT NULL")
g = SQL[Sub]("--sql\nSELECT id FROM customers")
h = SQL[tuple[Literal["email"], Email, None] | tuple[Literal["vip"], None, VipId]]("--sql\nSELECT kind, email, vip_id FROM contacts")
i = SQL[Named]("--sql\nSELECT name FROM customers")
# error: [column-type-mismatch] "Vip.id is VipId but query column 'id' infers app.ids.CustomerId"
j = SQL[Vip]("--sql\nSELECT c.id, v.email FROM customers c JOIN vips v ON v.id = c.id")
# error: [column-type-mismatch] "Either.id is VipId | str but query column 'id' infers int"
k = SQL[Either]("--sql\nSELECT length(name) AS id FROM customers WHERE name IS NOT NULL")
```

## Writing in the module that defines the type

```toml
[tool.sqlty.types]
"products.id" = "app.keys.ProductId"

[tool.sqlty]
param-types = true
```

`app/keys.py`:

```python
from typing import NewType
from sqlty import SQL

ProductId = NewType("ProductId", int)

# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
a = "--sql\nSELECT id FROM products WHERE id = %s"
# rewritten: from typing import NewType
# rewritten:
# rewritten: ProductId = NewType("ProductId", int)
# rewritten:
# rewritten: a = SQL[tuple[ProductId], tuple[ProductId | None]]("--sql\nSELECT id FROM products WHERE id = %s")
# fixed: from typing import NewType
# fixed: from sqlty import SQL
# fixed:
# fixed: ProductId = NewType("ProductId", int)
# fixed:
# fixed: a = SQL[tuple[ProductId], tuple[ProductId | None]]("--sql\nSELECT id FROM products WHERE id = %s")
```

## An entry that takes `None`

```toml
[tool.sqlty.types]
"customers.id" = "app.ids.CustomerId | None"
```

```python
from typing import Annotated, LiteralString, NamedTuple

from app.ids import CustomerId
from sqlty import SQL

class Text(NamedTuple):
    id: str

class Customer(NamedTuple):
    id: CustomerId | None

a = SQL[Customer]("--sql\nSELECT customer_id AS id FROM orders")
# error: [column-type-mismatch] "Text.id is str but query column 'id' infers app.ids.CustomerId | None"
b = SQL[Text]("--sql\nSELECT customer_id AS id FROM orders")
# error: [column-type-mismatch] "Customer.id is CustomerId but query column 'id' infers int"
c = SQL[Customer]("--sql\nSELECT id FROM products")

def fetch[T](query: Annotated[LiteralString, SQL], params: tuple[object, ...], form: type[T], /) -> list[T]: ...

def run(raw: bytes) -> None:
    # error: [param-type-mismatch] "parameter 1 expects int, got bytes"
    fetch("SELECT id FROM orders WHERE customer_id = %s", (raw,), int)
```
