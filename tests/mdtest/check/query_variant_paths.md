# Query variant paths

Paths that bind the same names are merged only when the merged conditions take exactly
those paths, so no variant combines conditions that no input can.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE foos (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
```

`db.py`:

```python
from typing import Annotated, LiteralString

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...
```

## A return in a nested branch keeps the conditions of the other paths

`b and not c` always adds `AS k`, so no input runs `SELECT id FROM foos ORDER BY k`.

```python
from typing import LiteralString

from db import fetch_all


def find(a: bool, b: bool, c: bool) -> list[tuple[int]]:
    query: LiteralString = "SELECT id"
    if b:
        if c:
            if a:
                return []
        else:
            query += " AS k"
    elif a:
        query += " + 0"
    query += " FROM foos" if b else " AS k FROM foos"
    query += "" if c else " ORDER BY k"
    # error:
    return fetch_all(query, tuple[int])
```

## Guards that return add no paths

Each guard tests its condition once, so the paths that pass it need not remember how.

```python
from typing import LiteralString

from db import fetch_all


def find(
    by_n: bool,
    a0: bool, b0: bool,
    a1: bool, b1: bool,
    a2: bool, b2: bool,
    a3: bool, b3: bool,
    a4: bool, b4: bool,
    a5: bool, b5: bool,
    a6: bool, b6: bool,
    a7: bool, b7: bool,
    a8: bool, b8: bool,
    a9: bool, b9: bool,
    a10: bool, b10: bool,
    a11: bool, b11: bool,
    a12: bool, b12: bool,
) -> list[tuple[str]]:
    column: LiteralString = "id"
    if a0:
        if b0:
            return []
    if a1:
        if b1:
            return []
    if a2:
        if b2:
            return []
    if a3:
        if b3:
            return []
    if a4:
        if b4:
            return []
    if a5:
        if b5:
            return []
    if a6:
        if b6:
            return []
    if a7:
        if b7:
            return []
    if a8:
        if b8:
            return []
    if a9:
        if b9:
            return []
    if a10:
        if b10:
            return []
    if a11:
        if b11:
            return []
    if a12:
        if b12:
            return []
    if by_n:
        column = "n"
    # error: [column-type-mismatch] "tuple[str] item 0 is str but query column 'id' infers int"
    # error: [column-type-mismatch] "tuple[str] item 0 is str but query column 'n' infers int (variant: line 63)"
    return fetch_all("SELECT " + column + " FROM foos", tuple[str])
```

## A variant equal to a marked operand is checked

The lexer reads a marked string by itself, not an operand of `+`, so a variant that is
only the operand is checked with the others.

```python
from typing import LiteralString

from db import fetch_all


def find(flag: bool) -> list[tuple[int]]:
    cond: LiteralString = "T 1" if flag else ""
    # error: [unparsed-query] "found: SELEC at Line: 1, Column: 1 (variant: line 7)"
    return fetch_all("--sql\nSELEC" + cond, tuple[int])
```

## Paths that differ in one opposite condition merge

`a and b` and `not a and b` bind `column` on the same line, so they merge into one path that
keeps only `b`: the paths stay under the limit of 4096.

```python
from typing import LiteralString

from db import fetch_all


def find(
    a0: bool, b0: bool,
    a1: bool, b1: bool,
    a2: bool, b2: bool,
    a3: bool, b3: bool,
    a4: bool, b4: bool,
    a5: bool, b5: bool,
    a6: bool, b6: bool,
    a7: bool, b7: bool,
    a8: bool, b8: bool,
    a9: bool, b9: bool,
    a10: bool, b10: bool,
    a11: bool, b11: bool,
    a12: bool, b12: bool,
) -> list[tuple[str]]:
    column: LiteralString = "id"
    if a0:
        column = "n"
    if b0:
        column = "n"
    if a0:
        pass
    if b0:
        pass
    if a1:
        column = "n"
    if b1:
        column = "n"
    if a1:
        pass
    if b1:
        pass
    if a2:
        column = "n"
    if b2:
        column = "n"
    if a2:
        pass
    if b2:
        pass
    if a3:
        column = "n"
    if b3:
        column = "n"
    if a3:
        pass
    if b3:
        pass
    if a4:
        column = "n"
    if b4:
        column = "n"
    if a4:
        pass
    if b4:
        pass
    if a5:
        column = "n"
    if b5:
        column = "n"
    if a5:
        pass
    if b5:
        pass
    if a6:
        column = "n"
    if b6:
        column = "n"
    if a6:
        pass
    if b6:
        pass
    if a7:
        column = "n"
    if b7:
        column = "n"
    if a7:
        pass
    if b7:
        pass
    if a8:
        column = "n"
    if b8:
        column = "n"
    if a8:
        pass
    if b8:
        pass
    if a9:
        column = "n"
    if b9:
        column = "n"
    if a9:
        pass
    if b9:
        pass
    if a10:
        column = "n"
    if b10:
        column = "n"
    if a10:
        pass
    if b10:
        pass
    if a11:
        column = "n"
    if b11:
        column = "n"
    if a11:
        pass
    if b11:
        pass
    if a12:
        column = "n"
    if b12:
        column = "n"
    if a12:
        pass
    if b12:
        pass
    # error: [column-type-mismatch] "tuple[str] item 0 is str but query column 'id' infers int"
    # error: [column-type-mismatch] "tuple[str] item 0 is str but query column 'n' infers int (variant: line 121)"
    return fetch_all("SELECT " + column + " FROM foos", tuple[str])
```

## A path whose conditions hold in another merges into it

Rebinding `b` forgets what was known about it, so the path through `else` covers the one
through `if a` that kept `column`.

```python
from typing import LiteralString

from db import fetch_all


def find(
    a0: bool, b0: bool,
    a1: bool, b1: bool,
    a2: bool, b2: bool,
    a3: bool, b3: bool,
    a4: bool, b4: bool,
    a5: bool, b5: bool,
    a6: bool, b6: bool,
    a7: bool, b7: bool,
    a8: bool, b8: bool,
    a9: bool, b9: bool,
    a10: bool, b10: bool,
    a11: bool, b11: bool,
    a12: bool, b12: bool,
) -> list[tuple[str]]:
    column: LiteralString = "id"
    if b0:
        column = "n"
    if a0:
        if b0:
            column = "id"
    else:
        b0 = True
    if b0:
        pass
    if b1:
        column = "n"
    if a1:
        if b1:
            column = "id"
    else:
        b1 = True
    if b1:
        pass
    if b2:
        column = "n"
    if a2:
        if b2:
            column = "id"
    else:
        b2 = True
    if b2:
        pass
    if b3:
        column = "n"
    if a3:
        if b3:
            column = "id"
    else:
        b3 = True
    if b3:
        pass
    if b4:
        column = "n"
    if a4:
        if b4:
            column = "id"
    else:
        b4 = True
    if b4:
        pass
    if b5:
        column = "n"
    if a5:
        if b5:
            column = "id"
    else:
        b5 = True
    if b5:
        pass
    if b6:
        column = "n"
    if a6:
        if b6:
            column = "id"
    else:
        b6 = True
    if b6:
        pass
    if b7:
        column = "n"
    if a7:
        if b7:
            column = "id"
    else:
        b7 = True
    if b7:
        pass
    if b8:
        column = "n"
    if a8:
        if b8:
            column = "id"
    else:
        b8 = True
    if b8:
        pass
    if b9:
        column = "n"
    if a9:
        if b9:
            column = "id"
    else:
        b9 = True
    if b9:
        pass
    if b10:
        column = "n"
    if a10:
        if b10:
            column = "id"
    else:
        b10 = True
    if b10:
        pass
    if b11:
        column = "n"
    if a11:
        if b11:
            column = "id"
    else:
        b11 = True
    if b11:
        pass
    if b12:
        column = "n"
    if a12:
        if b12:
            column = "id"
    else:
        b12 = True
    if b12:
        pass
    # error: [column-type-mismatch] "tuple[str] item 0 is str but query column 'id' infers int (variant: line 134)"
    # error: [column-type-mismatch] "tuple[str] item 0 is str but query column 'n' infers int (variant: line 23)"
    return fetch_all("SELECT " + column + " FROM foos", tuple[str])
```

## Statements between a query and its call keep their conditions

A guard after unrelated statements still drops the paths it returns on.

```python
from typing import LiteralString

from db import fetch_all


def find(a: bool, b: bool) -> list[tuple[int]]:
    query: LiteralString = "SELECT id FROM foos"
    if a:
        query = "SELECT 'x' AS id"
    if b:
        query = "SELECT 'y' AS id"
    total = 0
    for i in range(3):
        total += i
    if a:
        return []
    # error: [literal-mismatch] "tuple[int] item 0 is int but query column 'id' can be 'y' (variant: line 11)"
    return fetch_all(query, tuple[int])
```

## A condition bound again no longer holds

```python
from typing import LiteralString

from db import fetch_all


def find(a: bool, b: bool) -> list[tuple[int]]:
    query: LiteralString = "SELECT id FROM foos"
    if a:
        query = "SELECT 'x' AS id"
    total = 0
    a = b
    if a:
        return []
    # error: [literal-mismatch] "tuple[int] item 0 is int but query column 'id' can be 'x' (variant: line 9)"
    return fetch_all(query, tuple[int])
```

## A variable read by several calls

Each call reads the variable as the statements before it leave it.

```python
from typing import LiteralString

from db import fetch_all


def find(flag: bool) -> list[tuple[int]]:
    query: LiteralString = "SELECT id FROM foos"
    first = fetch_all(query, tuple[int])
    if flag:
        query = "SELECT 'x' AS id"
    # error: [literal-mismatch] "tuple[int] item 0 is int but query column 'id' can be 'x' (variant: line 10)"
    second = fetch_all(query, tuple[int])
    query = "SELECT n FROM foos"
    return first + second + fetch_all(query, tuple[int])
```

## A query in a method

```python
from typing import LiteralString

from db import fetch_all


class Repository:
    def find(self, flag: bool) -> list[tuple[int]]:
        query: LiteralString = "SELECT id FROM foos"
        if flag:
            query = "SELECT 'x' AS id"
        # error: [literal-mismatch] "tuple[int] item 0 is int but query column 'id' can be 'x' (variant: line 10)"
        return fetch_all(query, tuple[int])
```
