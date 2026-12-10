# json-shape-mismatch

A column built with `jsonb_build_object()`, `jsonb_agg()` and friends has a known JSON
shape (see `tests/mdtest/postgres/json_shapes.md`). `json-shape-mismatch` checks it against
the annotation of the row field that receives it: nested TypedDicts, `list[...]` and
`dict[str, ...]`.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, total NUMERIC(10, 2) NOT NULL);
CREATE TABLE lines (
    id INTEGER PRIMARY KEY,
    order_id INTEGER NOT NULL,
    sku TEXT NOT NULL,
    qty INTEGER NOT NULL,
    note TEXT
);
```

## What fits and what does not

Nested TypedDicts and lists, members that can be null, `total=False` keys, unions and
optional columns fit. `Any`, `object` and classes sqlty cannot see into accept any shape; so
does a JSON column of unknown shape.

A scalar of the wrong type is reported. A numeric value is an integer in JSON when it is integral, so Python reads an `int` or a
`float`; `Decimal` fits too.

`->` and `#>` take a member with the `null` it can hold: psycopg loads a JSON `null` as
`None`, and a JSON `null` passes `IS NOT NULL`. An array element can be missing, so it can
be `None` too. A member every object has, of a non-null value, is never `None`.

A helper's `tuple[...]` row type is checked item by item.

```python
from decimal import Decimal
from typing import Annotated, Any, LiteralString, TypedDict

from sqlty import SQL

class Item(TypedDict):
    sku: str
    qty: int
    note: str | None


class Basket(TypedDict):
    id: int
    lines: list[Item]


basket = SQL[Basket]("""--sql
SELECT
    o.id,
    coalesce(
        jsonb_agg(jsonb_build_object('sku', l.sku, 'qty', l.qty, 'note', l.note) ORDER BY l.id)
            FILTER (WHERE l.id IS NOT NULL),
        '[]'
    ) AS lines
FROM orders o LEFT JOIN lines l ON l.order_id = o.id
GROUP BY o.id""")


class NoteLine(TypedDict):
    note: str | None


class NoteOrder(TypedDict):
    lines: list[NoteLine]


notes = SQL[NoteOrder]("--sql\nSELECT coalesce(jsonb_agg(jsonb_build_object('note', note)), '[]') AS lines FROM lines")


class PartialDoc(TypedDict, total=False):
    id: int
    total: float


class PartialRow(TypedDict):
    doc: PartialDoc


partial = SQL[PartialRow]("--sql\nSELECT jsonb_build_object('id', id) AS doc FROM orders")


class AnyRow(TypedDict):
    a: Any
    b: object
    c: dict[str, Any]
    d: list[Any]
    e: Any | None


anyrow = SQL[AnyRow]("""--sql
SELECT
    jsonb_build_object('id', id) AS a,
    jsonb_agg(id) AS b,
    jsonb_build_object('id', id, 'n', jsonb_agg(total)) AS c,
    jsonb_agg(jsonb_build_object('id', id)) AS d,
    to_jsonb(total) AS e
FROM orders GROUP BY id, total""")


class IdDoc(TypedDict):
    id: int


class UnionRow(TypedDict):
    doc: IdDoc | None
    docs: list[IdDoc] | IdDoc


union = SQL[UnionRow]("""--sql
SELECT jsonb_build_object('id', id) AS doc, jsonb_agg(jsonb_build_object('id', id)) AS docs
FROM orders GROUP BY id""")


class Line(TypedDict):
    sku: str
    qty: str


class Order(TypedDict):
    id: int
    lines: list[Line]


# error: [json-shape-mismatch] "Order.lines is list[Line] but query column 'lines' builds JSON that does not fit: lines[].qty is str but the query builds an integer"
scalar = SQL[Order]("""--sql
SELECT o.id, (SELECT coalesce(jsonb_agg(jsonb_build_object('sku', l.sku, 'qty', l.qty)), '[]') FROM lines l WHERE l.order_id = o.id) AS lines
FROM orders o""")


class Summary(TypedDict):
    id: int
    a: int
    b: float
    c: Decimal
    d: str


# error: [json-shape-mismatch] "Summary.d is str but query column 'd' builds JSON"
number = SQL[Summary]("""--sql
SELECT id, to_jsonb(total) AS a, to_jsonb(total) AS b, to_jsonb(total) AS c, to_jsonb(total) AS d
FROM orders""")


class Row(TypedDict):
    note: str
    sku: str
    first: str
    nested: dict[str, str]


# error: [json-shape-mismatch] "Row.nested is dict[str, str] but query column 'nested' builds JSON that does not fit: nested.x can be null but is declared str"
# error: [nullable-mismatch] "Row.first is str but query column 'first' can be NULL"
# error: [nullable-mismatch] "Row.note is str but query column 'note' can be NULL"
extracted = SQL[Row]("""--sql
SELECT
    jsonb_build_object('a', note) -> 'a' AS note,
    jsonb_build_object('a', jsonb_build_object('b', sku)) #> '{a,b}' AS sku,
    jsonb_agg(sku) -> 0 AS first,
    jsonb_build_object('x', jsonb_build_object('a', note) -> 'a') AS nested
FROM lines
WHERE jsonb_build_object('a', note) -> 'a' IS NOT NULL
GROUP BY note, sku""")


def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> T: ...


# error: [json-shape-mismatch] "tuple[list[str]] item 0 is list[str] but query column 'notes' builds JSON that does not fit: notes[] can be null but is declared str"
elements = fetch_one("SELECT coalesce(jsonb_agg(note), '[]') AS notes FROM lines", tuple[list[str]])
nullable = fetch_one("SELECT coalesce(jsonb_agg(note), '[]') AS notes FROM lines", tuple[list[str | None]])
```

## Null members and required keys

A `LEFT JOIN` null-extends the row, so every member of `jsonb_agg(jsonb_build_object(...))`
can be `null`.

An object that only some branches build has optional members; a required key must be
built every time. A key the query never builds is missing.

```python
from typing import NotRequired, TypedDict

from sqlty import SQL

class Line(TypedDict):
    sku: str


class Order(TypedDict):
    id: int
    lines: list[Line]


# error: [json-shape-mismatch] "Order.lines is list[Line] but query column 'lines' builds JSON that does not fit: lines[].sku can be null but is declared str"
member = SQL[Order]("""--sql
SELECT o.id, jsonb_agg(jsonb_build_object('sku', l.sku)) AS lines
FROM orders o LEFT JOIN lines l ON l.order_id = o.id
GROUP BY o.id""")


class Strict(TypedDict):
    id: int
    extra: str


class Loose(TypedDict):
    id: int
    extra: NotRequired[str]


class Row(TypedDict):
    strict: Strict
    loose: Loose


# error: [json-shape-mismatch] "Row.strict is Strict but query column 'strict' builds JSON that does not fit: strict.extra is required by Strict but the query may omit it"
optional = SQL[Row]("""--sql
SELECT
    CASE WHEN total > 0 THEN jsonb_build_object('id', id, 'extra', 'x') ELSE jsonb_build_object('id', id) END AS strict,
    CASE WHEN total > 0 THEN jsonb_build_object('id', id, 'extra', 'x') ELSE jsonb_build_object('id', id) END AS loose
FROM orders""")
```

## A required key the query does not build

```python
from typing import TypedDict

from sqlty import SQL



class Doc(TypedDict):
    id: int
    name: str


class Row(TypedDict):
    doc: Doc


# error: [json-shape-mismatch] "Row.doc is Doc but query column 'doc' builds JSON that does not fit: doc.name is required by Doc but the query does not build it"
q = SQL[Row]("--sql\nSELECT jsonb_build_object('id', id) AS doc FROM orders")
```

## A key the type does not declare

```python
from typing import TypedDict

from sqlty import SQL



class Doc(TypedDict):
    id: int


class Row(TypedDict):
    doc: Doc


# error: [json-shape-mismatch] "Row.doc is Doc but query column 'doc' builds JSON that does not fit: doc has key 'total' that Doc does not declare"
q = SQL[Row]("--sql\nSELECT jsonb_build_object('id', id, 'total', total) AS doc FROM orders")
```

A TypedDict with `extra_items` takes keys it does not declare.

```python
from typing import TypedDict

from sqlty import SQL


class Doc(TypedDict, extra_items=float):
    id: int


class Row(TypedDict):
    doc: Doc


q = SQL[Row]("--sql\nSELECT jsonb_build_object('id', id, 'total', total) AS doc FROM orders")
```

## Maps

`jsonb_object_agg()` builds an object with arbitrary keys: a `dict[str, ...]`.

```python
from typing import TypedDict

from sqlty import SQL


class Row(TypedDict):
    totals: dict[str, float]
    by_user: dict[str, str]


# error: [json-shape-mismatch] "Row.by_user is dict[str, str] but query column 'by_user' builds JSON that does not fit: by_user[key] is str but the query builds a number"
q = SQL[Row]("""--sql
SELECT
    coalesce(jsonb_object_agg(id::TEXT, total), '{}') AS totals,
    coalesce(jsonb_object_agg(user_id::TEXT, total), '{}') AS by_user
FROM orders""")
```

A map is not a TypedDict, and an array is not a `dict`.

```python
from typing import TypedDict

from sqlty import SQL


class Doc(TypedDict):
    id: int


class Row(TypedDict):
    ids: dict[str, int]
    doc: Doc


# error: [json-shape-mismatch] "Row.ids is dict[str, int] but query column 'ids' builds JSON that does not fit: ids is dict[str, int] but the query builds an array"
# error: [json-shape-mismatch] "Row.doc is Doc but query column 'doc' builds JSON that does not fit: doc is Doc but the query builds a map"
q = SQL[Row]("""--sql
SELECT coalesce(jsonb_agg(id), '[]') AS ids, coalesce(jsonb_object_agg(id::TEXT, id), '{}') AS doc FROM orders""")
```

## Dataclasses

```python
from dataclasses import dataclass
from typing import TypedDict

from sqlty import SQL


class Doc(TypedDict):
    id: str


@dataclass
class Row:
    doc: Doc


# error: [json-shape-mismatch] "Row.doc is Doc but query column 'doc' builds JSON that does not fit: doc.id is str but the query builds an integer"
q = SQL[Row]("--sql\nSELECT jsonb_build_object('id', id) AS doc FROM orders")
```

## Pydantic models

A Pydantic model validates the JSON it gets, so its fields are checked against what
Pydantic accepts. In lax mode, a string may hold a number, a date or a UUID, so a string
fits every scalar field. A number never fits a `str`, and an
array or an object never fits a scalar. A strict field keeps the rules of a `TypedDict`.

```python
from decimal import Decimal

from pydantic import BaseModel, Field

from sqlty import SQL


class Line(BaseModel):
    sku: str
    qty: int


class Doc(BaseModel):
    id: int
    name: str
    total: Decimal
    lines: list[Line]


class Strict(BaseModel):
    id: int = Field(strict=True)


class Row(BaseModel):
    doc: Doc


class StrictRow(BaseModel):
    doc: Strict


fits = SQL[Row]("""--sql
SELECT jsonb_build_object(
    'id', id::TEXT, 'name', 'n', 'total', total,
    'lines', jsonb_build_array(jsonb_build_object('sku', 'a', 'qty', '1'))
) AS doc FROM orders""")
# error: [json-shape-mismatch] "Row.doc is Doc but query column 'doc' builds JSON that does not fit: doc.name is str but the query builds an integer; doc.lines[].qty is int but the query builds an array"
wrong = SQL[Row]("""--sql
SELECT jsonb_build_object(
    'id', id, 'name', id, 'total', total,
    'lines', jsonb_build_array(jsonb_build_object('sku', 'a', 'qty', jsonb_build_array(1)))
) AS doc FROM orders""")
# error: [json-shape-mismatch] "StrictRow.doc is Strict but query column 'doc' builds JSON that does not fit: doc.id is int but the query builds a string"
strict = SQL[StrictRow]("--sql\nSELECT jsonb_build_object('id', id::TEXT) AS doc FROM orders")
```

The fields of the model a query returns, and a `TypedDict` inside a lax field, take the
same conversions.

```python
from typing import TypedDict

from pydantic import BaseModel

from sqlty import SQL


class Ids(TypedDict):
    id: int


class Row(BaseModel):
    ids: list[int]
    doc: Ids


fits = SQL[Row]("--sql\nSELECT coalesce(jsonb_agg(id::TEXT), '[]') AS ids, jsonb_build_object('id', '1') AS doc FROM orders")
# error: [json-shape-mismatch] "Row.ids is list[int] but query column 'ids' builds JSON that does not fit: ids[] is int but the query builds an array"
wrong = SQL[Row]("--sql\nSELECT coalesce(jsonb_agg(jsonb_build_array(id)), '[]') AS ids, jsonb_build_object('id', 1) AS doc FROM orders")
```

## Enum labels

A labelled value is a string or an integer: it fits `str`, `int` or a `Literal`, whose
values are not compared with the labels.

`schema.sql`:

```sql
CREATE TYPE species AS ENUM ('dog', 'cat');
CREATE TABLE pet (id INTEGER PRIMARY KEY, species species NOT NULL, legs INTEGER NOT NULL CHECK (legs IN (2, 4)));
```

```python
from typing import Literal, TypedDict

from sqlty import SQL


class Pet(TypedDict):
    species: Literal["dog", "cat"]
    legs: Literal[2, 4]


class Loose(TypedDict):
    species: str
    legs: int


class Wrong(TypedDict):
    species: str
    legs: str


class Row(TypedDict):
    pet: Pet
    loose: Loose
    wrong: Wrong


# error: [json-shape-mismatch] "Row.wrong is Wrong but query column 'wrong' builds JSON that does not fit: wrong.legs is str but the query builds an integer"
q = SQL[Row]("""--sql
SELECT jsonb_build_object('species', species, 'legs', legs) AS pet, jsonb_build_object('species', species, 'legs', legs) AS loose, jsonb_build_object('species', species, 'legs', legs) AS wrong FROM pet""")
```

## Configuring the rule

```toml
[tool.sqlty.rules]
json-shape-mismatch = "ignore"
```

```python
from typing import TypedDict

from sqlty import SQL


class Doc(TypedDict):
    id: str


class Row(TypedDict):
    doc: Doc


q = SQL[Row]("--sql\nSELECT jsonb_build_object('id', id) AS doc FROM orders")
# error:
```
