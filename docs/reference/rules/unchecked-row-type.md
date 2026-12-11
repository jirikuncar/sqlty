---
order: 357
group: "rewrite"
severity: "error"
fixable: false
summary: "Row type sqlty cannot check, such as a union"
origin: "Python"
---

# unchecked-row-type

Default severity: **error**

## What it does

Flags a row type sqlty cannot check against its query: a union of row types
(`SQL[A | B]`, `SQL[Union[A, B]]`, a `type Row = A | B` alias) or
`SQL[Annotated[X, ...]]`. Without a schema whose `CHECK` splits the table into arms, as
here, `SQL[Card | Iban]` stays unchecked:

```python
from typing import Annotated, Literal, TypedDict

from sqlty import SQL


class Card(TypedDict):
    kind: Literal["card"]
    card_last4: str


class Iban(TypedDict):
    kind: Literal["iban"]
    iban: str


# error: [unchecked-row-type] "row type Card | Iban is a union, which sqlty cannot check against the query"
payments = SQL[Card | Iban]("--sql\nSELECT kind, card_last4, iban FROM payments")
# error: [unchecked-row-type] "row type Annotated[Card, "card"] is Annotated, which sqlty cannot check against the query"
cards = SQL[Annotated[Card, "card"]]("--sql\nSELECT kind, card_last4 FROM payments")
```

A union of tuples, or of `TypedDict`, `NamedTuple`, dataclass and Pydantic row types
(inline or through an alias), is checked when the query is a plain `SELECT` from one table whose
`CHECK` splits its rows into arms, such as one per `kind`: each arm's row type must fit
some member. For tuples, [`narrow-type`](narrow-type.md) names the arm and `check --fix`
writes the union of the arms. For named row types, the member whose `Literal` values match
the arm reports its own mismatches, such as `nullable-mismatch`, or
[`literal-mismatch`](literal-mismatch.md) names the arm when no member's values match. Arms the `WHERE`
rules out need no member. `SELECT *`, `DISTINCT`, a join, an aggregate, a window
function, a CTE, a `WHERE` that limits a column to some values, or more than 8 row
types (one per tag value of an arm) keep the union unchecked.

A `| None` is reported by [`optional-row`](optional-row.md) instead, and the rest
of the row type is checked. `Annotated[Any, ...]` opts out of checks, as `Any` does.
The rule reads the annotation as written: `typing.Union` and `Union` are
recognized, `t.Union` through `import typing as t` is not.

## Why is this bad?

sqlty would check nothing: a member whose fields do not match the query, or a
column that can be NULL under a `str` field, goes unreported. The psycopg
helpers build a union of tuples or of `TypedDict`s, but raise `TypeError` for a union of
other classes, even one `check` accepts.

## Fix

Name one row type that every row fits, such as a `TypedDict` with the fields of
both members, or split the query into one query per row type.
