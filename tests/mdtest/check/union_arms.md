# Union row types from CHECK arms

A plain single-table `SELECT` over a table whose `CHECK` is an OR of arms has one row
type per arm. A union of tuple row types passes when every arm's row type is covered by
some member.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE payments (
    id SERIAL PRIMARY KEY,
    kind TEXT NOT NULL,
    card_last4 TEXT,
    iban TEXT,
    CHECK ((kind = 'card' AND card_last4 IS NOT NULL AND iban IS NULL)
        OR (kind = 'iban' AND iban IS NOT NULL AND card_last4 IS NULL))
);
```

```python
from typing import Literal
from sqlty import SQL

ok = SQL[tuple[Literal["card"], str, None] | tuple[Literal["iban"], None, str]]("--sql\nSELECT kind, card_last4, iban FROM payments")

extra = SQL[tuple[Literal["card"], str, None] | tuple[Literal["iban"], None, str] | tuple[Literal["cash"], None, None]]("--sql\nSELECT kind, card_last4, iban FROM payments")

# error: [narrow-type] "SQL[tuple[Literal["card"], str, None] | tuple[Literal["iban"], str, str]] has no member for the row type tuple[typing.Literal['iban'], None, str]"
wrong = SQL[tuple[Literal["card"], str, None] | tuple[Literal["iban"], str, str]]("--sql\nSELECT kind, card_last4, iban FROM payments")

# error: [narrow-type] "SQL[tuple[Literal["card"], str, None] | tuple[Literal["card"], str, None]] has no member for the row type tuple[typing.Literal['iban'], None, str]"
missing = SQL[tuple[Literal["card"], str, None] | tuple[Literal["card"], str, None]]("--sql\nSELECT kind, card_last4, iban FROM payments")
```

`check --fix` writes the union of the arms.

```python
from typing import Literal
from sqlty import SQL

wrong = SQL[tuple[Literal["card"], str, None] | tuple[Literal["iban"], str, str]]("--sql\nSELECT kind, card_last4, iban FROM payments")
# fixed: import typing
# fixed: from typing import Literal
# fixed: from sqlty import SQL
# fixed:
# fixed: wrong = SQL[tuple[typing.Literal['card'], str, None] | tuple[typing.Literal['iban'], None, str]]("--sql\nSELECT kind, card_last4, iban FROM payments")
```

A member must also match the arm's literal values, so swapped or unknown tags are reported.

```python
from typing import Literal
from sqlty import SQL

# error: [narrow-type] "SQL[tuple[Literal["iban"], str, None] | tuple[Literal["card"], None, str]] has no member for the row type tuple[typing.Literal['card'], str, None]"
# error: [narrow-type] "SQL[tuple[Literal["iban"], str, None] | tuple[Literal["card"], None, str]] has no member for the row type tuple[typing.Literal['iban'], None, str]"
swapped = SQL[tuple[Literal["iban"], str, None] | tuple[Literal["card"], None, str]]("--sql\nSELECT kind, card_last4, iban FROM payments")
```

A wider member accepts an arm, as a union does in a type checker.

```python
from typing import Literal
from sqlty import SQL

# error:
wider = SQL[tuple[Literal["card"], str | None, None] | tuple[Literal["iban"], None, str]]("--sql\nSELECT kind, card_last4, iban FROM payments")
```

`ORDER BY` and `LIMIT` keep every row's type.

```python
from typing import Literal
from sqlty import SQL

# error:
ordered = SQL[tuple[Literal["card"], str, None] | tuple[Literal["iban"], None, str]]("--sql\nSELECT kind, card_last4, iban FROM payments ORDER BY id LIMIT 10")
```

## Arms the query excludes

An arm the query's `WHERE` contradicts returns no rows and needs no member.

```python
from typing import Literal
from sqlty import SQL

# error:
cards = SQL[tuple[Literal["card"], str, None] | tuple[Literal["card"], str, None]]("--sql\nSELECT kind, card_last4, iban FROM payments WHERE card_last4 IS NOT NULL")
```

## Arms with several tag values

An arm allowing several tag values is one row type per value, so either one member per value
or one member with all values covers it.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE payments (
    id SERIAL PRIMARY KEY,
    kind TEXT NOT NULL,
    card_last4 TEXT,
    iban TEXT,
    CHECK ((kind IN ('visa', 'amex') AND card_last4 IS NOT NULL AND iban IS NULL)
        OR (kind = 'iban' AND iban IS NOT NULL AND card_last4 IS NULL))
);
CREATE TABLE codes (
    kind TEXT NOT NULL,
    note TEXT,
    CHECK ((kind IN ('a', 'b', 'c', 'd', 'e', 'f', 'g', 'h') AND note IS NULL)
        OR (kind = 'i' AND note IS NOT NULL))
);
CREATE TABLE notes (note TEXT);
CREATE TABLE tags (
    kind TEXT NOT NULL,
    label TEXT,
    CHECK ((kind = 'a' AND label IS NOT NULL) OR (kind = 'b' AND label IS NOT NULL))
);
```

```python
from typing import Literal
from sqlty import SQL

each = SQL[tuple[Literal["visa"], str, None] | tuple[Literal["amex"], str, None] | tuple[Literal["iban"], None, str]]("--sql\nSELECT kind, card_last4, iban FROM payments")

joined = SQL[tuple[Literal["visa", "amex"], str, None] | tuple[Literal["iban"], None, str]]("--sql\nSELECT kind, card_last4, iban FROM payments")

# error: [narrow-type] "SQL[tuple[Literal["visa"], str, None] | tuple[Literal["iban"], None, str]] has no member for the row type tuple[typing.Literal['amex'], str, None]"
partial = SQL[tuple[Literal["visa"], str, None] | tuple[Literal["iban"], None, str]]("--sql\nSELECT kind, card_last4, iban FROM payments")
```

More than 8 row types, or a table without arms, stay unchecked.

```python
from sqlty import SQL

# error: [unchecked-row-type]
many = SQL[tuple[str, None] | tuple[str, str]]("--sql\nSELECT kind, note FROM codes")
# error: [unchecked-row-type]
plain = SQL[tuple[str] | tuple[None]]("--sql\nSELECT note FROM notes")
```

Arms with the same row type need one member, and a member of another length covers no arm.

```python
from sqlty import SQL

# error:
same = SQL[tuple[str] | tuple[int]]("--sql\nSELECT label FROM tags")
# error: [narrow-type] "SQL[tuple[str] | tuple[int]] has no member for the row type tuple[typing.Literal['a'], str]"
# error: [narrow-type] "SQL[tuple[str] | tuple[int]] has no member for the row type tuple[typing.Literal['b'], str]"
short = SQL[tuple[str] | tuple[int]]("--sql\nSELECT kind, label FROM tags")
```

## Shapes that stay unchecked

`SELECT *`, `DISTINCT`, a window function, an aggregate, a join, a `WHERE` on the discriminator or a
CTE has no per-arm row type from the one pass, so the union stays `unchecked-row-type`.

```python
from sqlty import SQL

# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
window = SQL[tuple[int] | tuple[str]]("--sql\nSELECT first_value(card_last4) OVER (ORDER BY id) FROM payments")
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
grouped = SQL[tuple[int] | tuple[str]]("--sql\nSELECT count(*) FROM payments")
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
filtered = SQL[tuple[int] | tuple[str]]("--sql\nSELECT kind FROM payments WHERE kind = 'card'")
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
# error: [select-star]
star = SQL[tuple[int] | tuple[str]]("--sql\nSELECT * FROM payments")
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
joined = SQL[tuple[int] | tuple[str]]("--sql\nSELECT a.kind FROM payments a JOIN payments b ON a.id = b.id")
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
distinct = SQL[tuple[int] | tuple[str]]("--sql\nSELECT DISTINCT kind FROM payments")
# error: [unknown-column]
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
unknown = SQL[tuple[int] | tuple[str]]("--sql\nSELECT nope FROM payments")
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
no_rows = SQL[tuple[int] | tuple[str]]("--sql\nSELECT kind FROM payments WHERE card_last4 IS NOT NULL AND iban IS NOT NULL")
# error: [unchecked-row-type] "row type tuple[int] | tuple[str] is a union, which sqlty cannot check against the query"
cte = SQL[tuple[int] | tuple[str]]("--sql\nWITH p AS (SELECT kind FROM payments) SELECT kind FROM p")
```

## Class members

A union of `TypedDict`, `NamedTuple`, dataclass or Pydantic row types, inline or through
an alias, is checked the same way: every arm must fit some member. A member fits an arm
when its fields match the arm's columns, so the `Literal` discriminator picks the member.
An arm no member fits reports the mismatches of the one member whose literals match it,
or `literal-mismatch` naming the arm otherwise.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE payments (
    id SERIAL PRIMARY KEY,
    kind TEXT NOT NULL,
    card_last4 TEXT,
    iban TEXT,
    CHECK ((kind = 'card' AND card_last4 IS NOT NULL AND iban IS NULL)
        OR (kind = 'iban' AND iban IS NOT NULL AND card_last4 IS NULL))
);
CREATE TABLE notes (note TEXT);
```

```python
from dataclasses import dataclass
from typing import Literal, NamedTuple, TypedDict, Union
from sqlty import SQL


class Card(TypedDict):
    kind: Literal["card"]
    card_last4: str
    iban: None


class Iban(TypedDict):
    kind: Literal["iban"]
    card_last4: None
    iban: str


class WrongIban(TypedDict):
    kind: Literal["iban"]
    card_last4: str
    iban: str


class CardRow(NamedTuple):
    kind: Literal["card"]
    card_last4: str
    iban: None


@dataclass
class IbanRow:
    kind: Literal["iban"]
    card_last4: None
    iban: str


type Payment = Card | Iban

typed = SQL[Card | Iban]("--sql\nSELECT kind, card_last4, iban FROM payments")
spelled = SQL[Union[Card, Iban]]("--sql\nSELECT kind, card_last4, iban FROM payments")
aliased = SQL[Payment]("--sql\nSELECT kind, card_last4, iban FROM payments")
mixed = SQL[CardRow | IbanRow]("--sql\nSELECT kind, card_last4, iban FROM payments")

# error: [nullable-mismatch] "WrongIban.card_last4 is str but query column 'card_last4' can be NULL"
wrong = SQL[Card | WrongIban]("--sql\nSELECT kind, card_last4, iban FROM payments")

# error: [literal-mismatch] "SQL[Card | Card] has no member for the row type tuple[typing.Literal['iban'], None, str]"
missing = SQL[Card | Card]("--sql\nSELECT kind, card_last4, iban FROM payments")

cards = SQL[Card | Card]("--sql\nSELECT kind, card_last4, iban FROM payments WHERE card_last4 IS NOT NULL")
```

A string without the `--sql` marker is not a query, so its union is not checked, as for a
single row type.

```python
from typing import Literal, TypedDict
from sqlty import SQL


class Card(TypedDict):
    kind: Literal["card"]
    card_last4: str
    iban: None


class Iban(TypedDict):
    kind: Literal["iban"]
    card_last4: None
    iban: str


query = "SELECT 1"

# error:
unmarked = SQL[Card | Iban]("SELECT kind, card_last4, iban FROM payments")
# error:
named = SQL[Card | Iban](query)
```

A union with a member sqlty cannot resolve, or over a query without arms, stays unchecked.

```python
from typing import TypedDict
from sqlty import SQL
from elsewhere import Unknown


class Note(TypedDict):
    note: str | None


# error: [unchecked-row-type] "row type Note | Unknown is a union, which sqlty cannot check against the query"
unknown = SQL[Note | Unknown]("--sql\nSELECT note FROM notes")
# error: [unchecked-row-type] "row type Note | Note is a union, which sqlty cannot check against the query"
plain = SQL[Note | Note]("--sql\nSELECT note FROM notes")
```

## Class members with `literal-mismatch` off

A member's `Literal` values pick the arm it covers even when `literal-mismatch` is off.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
literal-mismatch = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE payments (
    id SERIAL PRIMARY KEY,
    kind TEXT NOT NULL,
    card_last4 TEXT,
    iban TEXT,
    CHECK ((kind = 'card' AND card_last4 IS NOT NULL AND iban IS NULL)
        OR (kind = 'iban' AND iban IS NOT NULL AND card_last4 IS NULL))
);
```

```python
from typing import Literal, TypedDict
from sqlty import SQL


class Card(TypedDict):
    kind: Literal["card"]
    card_last4: str
    iban: None


class WrongIban(TypedDict):
    kind: Literal["iban"]
    card_last4: str
    iban: str


# error: [nullable-mismatch] "WrongIban.card_last4 is str but query column 'card_last4' can be NULL"
wrong = SQL[Card | WrongIban]("--sql\nSELECT kind, card_last4, iban FROM payments")
```

## Class members sharing an arm's mismatch

An arm's mismatches are reported once, however many tag values share them, and a composite
field is compared with its type.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TYPE address AS (street TEXT, city TEXT);
CREATE TABLE notes (
    kind TEXT NOT NULL,
    note TEXT,
    home address,
    CHECK ((kind IN ('a', 'b') AND note IS NULL AND home IS NOT NULL)
        OR (kind = 'c' AND note IS NOT NULL AND home IS NULL))
);
```

```python
import typing
from typing import Literal, NamedTuple, TypedDict, Union
from sqlty import SQL


class Address(NamedTuple):
    street: str | None
    city: str | None


class AB(TypedDict):
    kind: Literal["a", "b"]
    note: str
    home: Address


class C(TypedDict):
    kind: Literal["c"]
    note: str
    home: None


# error: [nullable-mismatch] "AB.note is str but query column 'note' can be NULL"
shared = SQL[AB | C]("--sql\nSELECT kind, note, home FROM notes")
# error: [unchecked-row-type] "row type Union[AB, tuple[str]] is a union, which sqlty cannot check against the query"
mixed = SQL[Union[AB, tuple[str]]]("--sql\nSELECT kind, note, home FROM notes")
# error: [unchecked-row-type] "row type typing.Union[AB, tuple[str]] is a union, which sqlty cannot check against the query"
qualified = SQL[typing.Union[AB, tuple[str]]]("--sql\nSELECT kind, note, home FROM notes")
```
