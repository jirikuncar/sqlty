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
