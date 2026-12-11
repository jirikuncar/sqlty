# Rule severity

Every rule has a severity of `error`, `warn` or `ignore`, set per rule in `[tool.sqlty.rules]`. Each
rule below is shown twice on the same input: at `error` it reports, at `ignore` it is silent. The
reporting twin fails when a rule is deleted or renamed, the silent twin when `ignore` stops
turning a rule off. A rule that is off by default (`first-row-of-many`, `unparsed-query`) is
turned on by the same setting.

## Rules that read a schema

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, name TEXT NOT NULL, legacy_email TEXT);
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER, status TEXT NOT NULL CHECK (status IN ('pending', 'paid')), total NUMERIC(10, 2) NOT NULL);
```

### At error

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.deprecated-columns]
"users.legacy_email" = {}

[tool.sqlty.rules]
stale-rewrite = "ignore"
cross-join = "error"
nullable-not-in = "error"
select-star = "error"
deprecated-column = "error"
literal-mismatch = "error"
duplicate-column = "error"
json-shape-mismatch = "error"
column-count-mismatch = "error"
column-type-mismatch = "error"
typeddict-key-mismatch = "error"
typeddict-inheritance = "error"
unchecked-row-type = "error"
param-type-mismatch = "error"
first-row-of-many = "error"
unparsed-query = "error"
unknown-table = "error"
unused-ignore = "error"
```

```python
from typing import Annotated, LiteralString, Literal, NamedTuple, TypedDict

import psycopg
from sqlty import SQL


def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...]) -> None: ...


class Order(TypedDict):
    status: Literal["pending"]


class Pair(TypedDict):
    id: int


class Doc(TypedDict):
    id: int
    total: str


class Holder(TypedDict):
    doc: Doc


class Named(NamedTuple):
    id: int


class Wrong(TypedDict):
    id: str
    name: str


class Closed(TypedDict, closed=True):
    id: int
    name: str


class Base(TypedDict, closed=True):
    id: int


# error: [typeddict-inheritance] "Child cannot set closed=False: base Base is closed"
# error: [typeddict-inheritance] "Child cannot add key 'name' to closed base Base"
class Child(Base, closed=False):
    name: str


class A(TypedDict):
    id: int


class B(TypedDict):
    id: str


conn = psycopg.connect("")

# error: [cross-join] "`orders` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
cross = SQL("--sql\nSELECT users.id AS u, orders.id AS o FROM users, orders")
# error: [nullable-not-in] "`NOT IN` over `user_id`, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`"
not_in = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT user_id FROM orders)")
# error: [select-star] "SELECT * used — expand to explicit column list"
star = SQL[tuple[int, str, str, str | None]]("--sql\nSELECT * FROM users")
# error: [deprecated-column] "`users.legacy_email` is deprecated"
deprecated = SQL("--sql\nSELECT legacy_email FROM users")
# error: [literal-mismatch] "Order.status is Literal['pending'] but query column 'status' can be 'paid'"
literal = SQL[Order]("--sql\nSELECT status FROM orders")
# error: [duplicate-column] "columns `u.id` and `o.id` are both named `id`, and a row mapped by name keeps only the last: alias one, as in `o.id AS o_id`"
duplicate = SQL[Pair]("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON o.user_id = u.id")
# error: [json-shape-mismatch] "Holder.doc is Doc but query column 'doc' builds JSON that does not fit: doc.total is str but the query builds a number"
shape = SQL[Holder]("--sql\nSELECT jsonb_build_object('id', id, 'total', total) AS doc FROM orders")
# error: [column-count-mismatch] "Named has 1 fields but query returns 2 columns"
count = SQL[Named]("--sql\nSELECT id, name FROM users")
# error: [column-type-mismatch] "Wrong.id is str but query column 'id' infers int"
mismatch = SQL[Wrong]("--sql\nSELECT id, name FROM users")
# error: [typeddict-key-mismatch] "Closed has no key for query column 'email'"
# error: [typeddict-key-mismatch] "Closed.name is required but missing from query"
keys = SQL[Closed]("--sql\nSELECT id, email FROM users")
child = SQL[Child]("--sql\nSELECT id, name FROM users")
# error: [unchecked-row-type] "row type A | B is a union, which sqlty cannot check against the query"
unchecked = SQL[A | B]("--sql\nSELECT id FROM users")
# error: [param-type-mismatch] "parameter 1 expects int, got bytes"
execute("DELETE FROM users WHERE id = %s", (b"1",))
# error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
conn.execute("SELECT name FROM users").fetchone()
# error: [unparsed-query] "query does not parse"
unparsed = SQL("--sql\nSELECT NULL::xml IS DOCUMENT")
# error: [unknown-table] "table `nowhere` is not defined in the schema"
unknown = SQL("--sql\nSELECT id FROM nowhere")
# error: [unused-ignore] "'# sqlty: ignore' suppresses no diagnostic"
x = 1  # sqlty: ignore
```

### At ignore

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.deprecated-columns]
"users.legacy_email" = {}

[tool.sqlty.rules]
stale-rewrite = "ignore"
cross-join = "ignore"
nullable-not-in = "ignore"
select-star = "ignore"
deprecated-column = "ignore"
literal-mismatch = "ignore"
duplicate-column = "ignore"
json-shape-mismatch = "ignore"
column-count-mismatch = "ignore"
column-type-mismatch = "ignore"
typeddict-key-mismatch = "ignore"
typeddict-inheritance = "ignore"
unchecked-row-type = "ignore"
param-type-mismatch = "ignore"
first-row-of-many = "ignore"
unparsed-query = "ignore"
unknown-table = "ignore"
unused-ignore = "ignore"
```

```python
from typing import Annotated, LiteralString, Literal, NamedTuple, TypedDict

import psycopg
from sqlty import SQL


def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...]) -> None: ...


class Order(TypedDict):
    status: Literal["pending"]


class Pair(TypedDict):
    id: int


class Doc(TypedDict):
    id: int
    total: str


class Holder(TypedDict):
    doc: Doc


class Named(NamedTuple):
    id: int


class Wrong(TypedDict):
    id: str
    name: str


class Closed(TypedDict, closed=True):
    id: int
    name: str


class Base(TypedDict, closed=True):
    id: int


class Child(Base, closed=False):
    name: str


class A(TypedDict):
    id: int


class B(TypedDict):
    id: str


conn = psycopg.connect("")

cross = SQL("--sql\nSELECT users.id AS u, orders.id AS o FROM users, orders")
not_in = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT user_id FROM orders)")
star = SQL[tuple[int, str, str, str | None]]("--sql\nSELECT * FROM users")
deprecated = SQL("--sql\nSELECT legacy_email FROM users")
literal = SQL[Order]("--sql\nSELECT status FROM orders")
duplicate = SQL[Pair]("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON o.user_id = u.id")
shape = SQL[Holder]("--sql\nSELECT jsonb_build_object('id', id, 'total', total) AS doc FROM orders")
count = SQL[Named]("--sql\nSELECT id, name FROM users")
mismatch = SQL[Wrong]("--sql\nSELECT id, name FROM users")
keys = SQL[Closed]("--sql\nSELECT id, email FROM users")
child = SQL[Child]("--sql\nSELECT id, name FROM users")
unchecked = SQL[A | B]("--sql\nSELECT id FROM users")
execute("DELETE FROM users WHERE id = %s", (b"1",))
conn.execute("SELECT name FROM users").fetchone()
unparsed = SQL("--sql\nSELECT NULL::xml IS DOCUMENT")
unknown = SQL("--sql\nSELECT id FROM nowhere")
x = 1  # sqlty: ignore
# error:
```

## Rules that need no schema

Without a schema `SELECT *` has no columns to expand to, and a query that reads a table the
code does not define has no inferable row type.

### At error

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
select-star-no-schema = "error"
untyped-query = "error"
```

```python
from sqlty import SQL, UNTYPED

# error: [select-star-no-schema] "SELECT * used but no schema available"
star = SQL[tuple[str]]("--sql\nSELECT * FROM users")
# error: [untyped-query] "SQL[UNTYPED] has no inferable row type: columns `x`, `y` are untyped; add casts (for example id::INTEGER) or a schema"
untyped = SQL[UNTYPED]("--sql\nSELECT x, y FROM pairs")
```

### At ignore

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
select-star-no-schema = "ignore"
untyped-query = "ignore"
```

```python
from sqlty import SQL, UNTYPED

# error:
star = SQL[tuple[str]]("--sql\nSELECT * FROM users")
untyped = SQL[UNTYPED]("--sql\nSELECT x, y FROM pairs")
```
