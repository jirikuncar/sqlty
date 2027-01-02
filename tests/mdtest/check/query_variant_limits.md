# Query variant limits

The bounds of the walk that reads query variants. Past one, the query is reported, never
checked on part of its variants.

```toml
[tool.sqlty.rules]
dynamic-query = "warn"
unchecked-query = "warn"
```

`schema.sql`:

```sql
CREATE TABLE foos (id INTEGER PRIMARY KEY, foo TEXT, n INTEGER NOT NULL);
```

`db.py`:

```python
from typing import Annotated, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...
```

## Preview off leaves the query dynamic

```toml
[tool.sqlty]
preview = false

[tool.sqlty.rules]
dynamic-query = "warn"
```

```python
from db import fetch_all


def find(flag: bool) -> list[tuple[str]]:
    column = "id" if flag else "n"
    # error: [dynamic-query] "query is not a string literal, so it is not checked"
    return fetch_all("SELECT " + column + " FROM foos", tuple[str])
```

## A lower max-query-variants

```toml
[tool.sqlty]
max-query-variants = 1

[tool.sqlty.rules]
dynamic-query = "warn"
```

```python
from db import fetch_all


def find(flag: bool) -> list[tuple[int]]:
    column = "id" if flag else "n"
    # error: [dynamic-query] "query has 2 variants, more than max-query-variants (1), so it is not checked"
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])
```

## Too many variants of a composition is unchecked-query

```toml
[tool.sqlty]
max-query-variants = 1

[tool.sqlty.rules]
unchecked-query = "warn"
```

```python
from psycopg import sql

from db import fetch_all


def find(flag: bool) -> list[tuple[int]]:
    column = "id" if flag else "n"
    # error: [unchecked-query] "query has 2 variants, more than max-query-variants (1)"
    return fetch_all(sql.SQL("SELECT {} FROM foos").format(sql.Identifier(column)), tuple[int])
```

## Paths the walk does not follow

Functions are followed 8 calls deep. A name or call the walk cannot read statically leaves
the query dynamic, and a call inside a loop, a `try` or a `with` block reads the paths before it.

```python
from typing import LiteralString

from db import fetch_all


def part0() -> LiteralString:
    return "id"


def part1() -> LiteralString:
    return part0()


def part2() -> LiteralString:
    return part1()


def part3() -> LiteralString:
    return part2()


def part4() -> LiteralString:
    return part3()


def part5() -> LiteralString:
    return part4()


def part6() -> LiteralString:
    return part5()


def part7() -> LiteralString:
    return part6()


def part8() -> LiteralString:
    return part7()


def part9() -> LiteralString:
    return part8()


def find(flag: bool) -> list[tuple[int]]:
    column = "n" if flag else part8()
    # error: [dynamic-query]
    rows = fetch_all("SELECT " + column + " FROM foos", tuple[int])
    other = "foo" if flag else part7()
    # error: [column-type-mismatch] "(variant: line 49)"
    return fetch_all("SELECT " + other + " FROM foos", tuple[int])


import contextlib
from typing import Literal


# The walk stops at 4096 paths, or `max-query-variants` if that is larger.
def many_paths(f0: bool, f1: bool, f2: bool, f3: bool, f4: bool, f5: bool, f6: bool, f7: bool, f8: bool, f9: bool, f10: bool, f11: bool, f12: bool) -> list[tuple[int]]:
    query = "SELECT id FROM foos WHERE TRUE"
    if f0:
        query += " AND n = 0"
    if f1:
        query += " AND n = 1"
    if f2:
        query += " AND n = 2"
    if f3:
        query += " AND n = 3"
    if f4:
        query += " AND n = 4"
    if f5:
        query += " AND n = 5"
    if f6:
        query += " AND n = 6"
    if f7:
        query += " AND n = 7"
    if f8:
        query += " AND n = 8"
    if f9:
        query += " AND n = 9"
    if f10:
        query += " AND n = 10"
    if f11:
        query += " AND n = 11"
    if f12:
        query += " AND n = 12"
    # error: [dynamic-query] "query has over 4096 variants, more than max-query-variants (64)"
    return fetch_all(query, tuple[int])


def deep_expression() -> list[tuple[int]]:
    query = "SELECT id FROM foos" + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " " + " "
    # error: [dynamic-query]
    return fetch_all(query, tuple[int])


def unbound(flag: bool) -> list[tuple[str]]:
    if flag:
        column = "foo"
    # error: [nullable-mismatch]
    return fetch_all("SELECT " + column + " FROM foos", tuple[str])


def outer(flag: bool) -> None:
    column = "id" if flag else "n"

    def find() -> list[tuple[int]]:
        # error: [dynamic-query]
        return fetch_all("SELECT " + column + " FROM foos", tuple[int])


# A context manager can swallow an exception halfway through its block.
def suppressed(flag: bool) -> list[tuple[int]]:
    column = "id"
    with contextlib.suppress(KeyError):
        column = {"a": "n"}["b"]
    # error: [dynamic-query]
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])


ORDER = {"asc": "ASC", "desc": "DESC"}


def unpacked(pair: tuple[str, str]) -> list[tuple[int]]:
    column, *rest = pair
    # error: [dynamic-query]
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])


def repeated() -> list[tuple[int]]:
    column = "id"
    column *= 2
    # error: [dynamic-query]
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])


def caught() -> list[tuple[int]]:
    column = "id"
    try:
        pass
    except ValueError as column:
        pass
    # error: [dynamic-query]
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])


def captured(value: object) -> list[tuple[int]]:
    column = "id"
    match value:
        case str(column):
            pass
    # error: [dynamic-query]
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])


def declared() -> list[tuple[int]]:
    global ORDER
    ORDER = {"asc": "DESC"}
    # error: [dynamic-query]
    return fetch_all("SELECT id FROM foos ORDER BY id " + ORDER["asc"], tuple[int])


def walrus(columns: list[str]) -> list[tuple[int]]:
    if (column := columns[0]) is None:
        column = "id"
    # error: [dynamic-query]
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])


def nested() -> list[tuple[int]]:
    def column() -> str:
        return "id"

    # error: [dynamic-query]
    return fetch_all("SELECT " + column() + " FROM foos", tuple[int])


def not_a_string(direction: Literal["asc", "desc"]) -> list[tuple[int]]:
    # error: [dynamic-query]
    return fetch_all(ORDER, tuple[int])


def mixed() -> list[tuple[int]]:
    count = 1
    # error: [dynamic-query]
    return fetch_all("SELECT id FROM foos LIMIT " + count, tuple[int])


def unreachable(flag: bool) -> list[tuple[int]]:
    column = "id" if flag else "n"
    raise NotImplementedError
    # error: [dynamic-query]
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])


COLUMN = "id"


class Repository:
    # error: [dynamic-query]
    rows = fetch_all("SELECT " + COLUMN + " FROM foos", tuple[int])


def nothing(flag: bool) -> LiteralString:
    if flag:
        return "id"
    return


def imported() -> list[tuple[int]]:
    from os import sep

    # error: [dynamic-query]
    return fetch_all("SELECT id FROM foos" + sep, tuple[int])


def bare(flag: bool) -> list[tuple[int]]:
    # error: [dynamic-query]
    return fetch_all("SELECT " + nothing(flag) + " FROM foos", tuple[int])


def added() -> list[tuple[int]]:
    # error: [dynamic-query]
    return fetch_all("SELECT id FROM foos" + ORDER + "x", tuple[int])


def indexed() -> list[tuple[int]]:
    # error: [dynamic-query]
    return fetch_all("SELECT id FROM foos" + "abc"[0], tuple[int])


def keyed(flag: bool) -> list[tuple[int]]:
    # error: [dynamic-query]
    return fetch_all("SELECT id FROM foos" + {"a" if flag else "b": "c"}["a"], tuple[int])


def bad_key() -> list[tuple[int]]:
    query = {"a": "SELECT id FROM foos"}[{}]
    # error: [dynamic-query] "query is not a string literal, so it is not checked"
    return fetch_all(query, tuple[int])


def bad_dict_key() -> list[tuple[int]]:
    query = {{}: "SELECT id FROM foos"}["a"]
    # error: [dynamic-query] "query is not a string literal, so it is not checked"
    return fetch_all(query, tuple[int])
```

## Parts that multiply

Thirteen parts of two values are 8192 queries, however they are put together. The walk stops
once it holds more than 4096 values, so its cost does not double with each part.

### Added parameters

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def find(a: Literal["0", "1"], b: Literal["0", "1"], c: Literal["0", "1"], d: Literal["0", "1"], e: Literal["0", "1"], f: Literal["0", "1"], g: Literal["0", "1"], h: Literal["0", "1"], i: Literal["0", "1"], j: Literal["0", "1"], k: Literal["0", "1"], l: Literal["0", "1"], m: Literal["0", "1"]) -> list[tuple[int]]:
    # error: [dynamic-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all("SELECT 1" + a + b + c + d + e + f + g + h + i + j + k + l + m, tuple[int])
```

### Parameters of a composition

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def formatted(a: Literal["0", "1"], b: Literal["0", "1"], c: Literal["0", "1"], d: Literal["0", "1"], e: Literal["0", "1"], f: Literal["0", "1"], g: Literal["0", "1"], h: Literal["0", "1"], i: Literal["0", "1"], j: Literal["0", "1"], k: Literal["0", "1"], l: Literal["0", "1"], m: Literal["0", "1"]) -> list[tuple[int]]:
    # error: [unchecked-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all(sql.SQL("SELECT 1{}{}{}{}{}{}{}{}{}{}{}{}{}").format(sql.SQL(a), sql.SQL(b), sql.SQL(c), sql.SQL(d), sql.SQL(e), sql.SQL(f), sql.SQL(g), sql.SQL(h), sql.SQL(i), sql.SQL(j), sql.SQL(k), sql.SQL(l), sql.SQL(m)), tuple[int])


def joined(a: Literal["0", "1"], b: Literal["0", "1"], c: Literal["0", "1"], d: Literal["0", "1"], e: Literal["0", "1"], f: Literal["0", "1"], g: Literal["0", "1"], h: Literal["0", "1"], i: Literal["0", "1"], j: Literal["0", "1"], k: Literal["0", "1"], l: Literal["0", "1"], m: Literal["0", "1"]) -> list[tuple[int]]:
    # error: [unchecked-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all("".join(["SELECT 1", a, b, c, d, e, f, g, h, i, j, k, l, m]), tuple[int])
```

### Arguments of a helper

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def number(a: LiteralString, b: LiteralString, c: LiteralString, d: LiteralString, e: LiteralString, f: LiteralString, g: LiteralString, h: LiteralString, i: LiteralString, j: LiteralString, k: LiteralString, l: LiteralString, m: LiteralString) -> LiteralString:
    return a + b + c + d + e + f + g + h + i + j + k + l + m


def find(a: Literal["0", "1"], b: Literal["0", "1"], c: Literal["0", "1"], d: Literal["0", "1"], e: Literal["0", "1"], f: Literal["0", "1"], g: Literal["0", "1"], h: Literal["0", "1"], i: Literal["0", "1"], j: Literal["0", "1"], k: Literal["0", "1"], l: Literal["0", "1"], m: Literal["0", "1"]) -> list[tuple[int]]:
    # error: [dynamic-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all("SELECT 1" + number(a, b, c, d, e, f, g, h, i, j, k, l, m), tuple[int])
```

### Helpers that call helpers

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def twice0(flag: bool) -> LiteralString:
    return "0" if flag else "1"


def twice1(flag: bool) -> LiteralString:
    return twice0(flag) + twice0(flag)


def twice2(flag: bool) -> LiteralString:
    return twice1(flag) + twice1(flag)


def twice3(flag: bool) -> LiteralString:
    return twice2(flag) + twice2(flag)


def twice4(flag: bool) -> LiteralString:
    return twice3(flag) + twice3(flag)


def find(flag: bool) -> list[tuple[int]]:
    # error: [dynamic-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all("SELECT 1" + twice4(flag), tuple[int])
```

### Two names of 128 values each

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def find(a: Literal["0", "1"], b: Literal["0", "1"], c: Literal["0", "1"], d: Literal["0", "1"], e: Literal["0", "1"], f: Literal["0", "1"], g: Literal["0", "1"], h: Literal["0", "1"], i: Literal["0", "1"], j: Literal["0", "1"], k: Literal["0", "1"], l: Literal["0", "1"], m: Literal["0", "1"], n: Literal["0", "1"]) -> list[tuple[int]]:
    left = a + b + c + d + e + f + g
    right = h + i + j + k + l + m + n
    # error: [dynamic-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all("SELECT 1" + left + right, tuple[int])
```

### Branches before the last part

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def find(f0: bool, f1: bool, f2: bool, f3: bool, f4: bool, f5: bool, f6: bool, a: Literal["0", "1"], b: Literal["0", "1"], c: Literal["0", "1"], d: Literal["0", "1"], e: Literal["0", "1"], f: Literal["0", "1"], g: Literal["0", "1"]) -> list[tuple[int]]:
    query = "SELECT id FROM foos WHERE TRUE"
    if f0:
        query += " AND n = 0"
    if f1:
        query += " AND n = 1"
    if f2:
        query += " AND n = 2"
    if f3:
        query += " AND n = 3"
    if f4:
        query += " AND n = 4"
    if f5:
        query += " AND n = 5"
    if f6:
        query += " AND n = 6"
    # error: [dynamic-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all(query + " LIMIT 1" + a + b + c + d + e + f + g, tuple[int])
```

### Branches before the return of a helper

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def filtered(f0: bool, f1: bool, f2: bool, f3: bool, f4: bool, f5: bool, f6: bool, a: Literal["0", "1"], b: Literal["0", "1"], c: Literal["0", "1"], d: Literal["0", "1"], e: Literal["0", "1"], f: Literal["0", "1"], g: Literal["0", "1"]) -> LiteralString:
    query = "SELECT id FROM foos WHERE TRUE"
    if f0:
        query += " AND n = 0"
    if f1:
        query += " AND n = 1"
    if f2:
        query += " AND n = 2"
    if f3:
        query += " AND n = 3"
    if f4:
        query += " AND n = 4"
    if f5:
        query += " AND n = 5"
    if f6:
        query += " AND n = 6"
    return query + " LIMIT 1" + a + b + c + d + e + f + g


def find(flag: bool) -> list[tuple[int]]:
    # error: [dynamic-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all(filtered(flag, flag, flag, flag, flag, flag, flag), tuple[int])
```

## Equal values count once

Each call has five `return`s but two values, so the query has 64 variants and is checked.

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def direction(key: int) -> LiteralString:
    if key == 1:
        return " ASC"
    if key == 2:
        return " ASC"
    if key == 3:
        return " ASC"
    if key == 4:
        return " ASC"
    return " DESC"


def find(key: int) -> list[tuple[int]]:
    # error: [unknown-column] "nope"
    return fetch_all("SELECT nope FROM foos ORDER BY id" + direction(key) + ", n" + direction(key + 1) + ", foo" + direction(key + 2) + ", id" + direction(key + 3) + ", n" + direction(key + 4) + ", foo" + direction(key + 5), tuple[int])
```

### Equal arguments of a helper

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def joined(a: LiteralString, b: LiteralString, c: LiteralString, d: LiteralString, e: LiteralString, f: LiteralString, g: LiteralString, h: LiteralString, i: LiteralString, j: LiteralString, k: LiteralString, l: LiteralString, m: LiteralString) -> LiteralString:
    return a + b + c + d + e + f + g + h + i + j + k + l + m


def find(flag: bool) -> list[tuple[int]]:
    # error: [unknown-column] "nope"
    return fetch_all("SELECT nope" + joined("" if flag else "", "" if flag and 1 else "", "" if flag and 2 else "", "" if flag and 3 else "", "" if flag and 4 else "", "" if flag and 5 else "", "" if flag and 6 else "", "" if flag and 7 else "", "" if flag and 8 else "", "" if flag and 9 else "", "" if flag and 10 else "", "" if flag and 11 else "", "" if flag and 12 else "") + " FROM foos", tuple[int])
```

### Names bound together

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def one(flag: bool) -> list[tuple[int]]:
    a, b, c, d, e, f, g, h, i, j, k, l, m = "" if flag and 1 else "", "" if flag and 2 else "", "" if flag and 3 else "", "" if flag and 4 else "", "" if flag and 5 else "", "" if flag and 6 else "", "" if flag and 7 else "", "" if flag and 8 else "", "" if flag and 9 else "", "" if flag and 10 else "", "" if flag and 11 else "", "" if flag and 12 else "", "" if flag and 13 else ""
    # error: [unknown-column] "nope"
    return fetch_all("SELECT nope" + a + b + c + d + e + f + g + h + i + j + k + l + m + " FROM foos", tuple[int])


def after(flag: bool, kind: Literal["x", "y", "z"]) -> list[tuple[int]]:
    name = kind
    a, b, c, d, e, f, g, h, i, j, k, l = "" if flag and 1 else "", "" if flag and 2 else "", "" if flag and 3 else "", "" if flag and 4 else "", "" if flag and 5 else "", "" if flag and 6 else "", "" if flag and 7 else "", "" if flag and 8 else "", "" if flag and 9 else "", "" if flag and 10 else "", "" if flag and 11 else "", "" if flag and 12 else ""
    # error: [unknown-column] "x"
    # error: [unknown-column] "y"
    # error: [unknown-column] "z"
    return fetch_all("SELECT " + name + a + b + c + d + e + f + g + h + i + j + k + l + " FROM foos", tuple[int])
```

### Branches before a case that leaves

Both arms of an unknown subject hold every path.

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def find(kind: str, a: bool, b: bool, c: bool, d: bool, e: bool, f: bool, g: bool, h: bool, i: bool, j: bool, k: bool, l: bool) -> list[tuple[int]]:
    q = ""
    if a:
        q += "a"
    if b:
        q += "b"
    if c:
        q += "c"
    if d:
        q += "d"
    if e:
        q += "e"
    if f:
        q += "f"
    if g:
        q += "g"
    if h:
        q += "h"
    if i:
        q += "i"
    if j:
        q += "j"
    if k:
        q += "k"
    if l:
        q += "l"
    match kind:
        case "x":
            raise ValueError
    q = ""
    # error: [unknown-column] "nope"
    return fetch_all("SELECT nope FROM foos" + q, tuple[int])
```

## Equal texts still stop past the limit

Thirteen parameters give 14 texts in 8192 ways. The ways are counted, as each binds the
parameters differently.

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def find(a: Literal["", " "], b: Literal["", " "], c: Literal["", " "], d: Literal["", " "], e: Literal["", " "], f: Literal["", " "], g: Literal["", " "], h: Literal["", " "], i: Literal["", " "], j: Literal["", " "], k: Literal["", " "], l: Literal["", " "], m: Literal["", " "]) -> list[tuple[int]]:
    # error: [dynamic-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all("SELECT 1" + a + b + c + d + e + f + g + h + i + j + k + l + m, tuple[int])


def arms(a: bool, b: bool, c: bool, d: bool, e: bool, f: bool, g: bool, h: bool, i: bool, j: bool, k: bool, l: bool, m: bool, n: bool, o: bool) -> list[tuple[int]]:
    # error: [unchecked-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all(sql.SQL("SELECT 1{}{}{}{}{}{}{}{}{}{}{}{}{}{}{}").format(sql.SQL("") if a else sql.SQL(""), sql.SQL("") if b else sql.SQL(""), sql.SQL("") if c else sql.SQL(""), sql.SQL("") if d else sql.SQL(""), sql.SQL("") if e else sql.SQL(""), sql.SQL("") if f else sql.SQL(""), sql.SQL("") if g else sql.SQL(""), sql.SQL("") if h else sql.SQL(""), sql.SQL("") if i else sql.SQL(""), sql.SQL("") if j else sql.SQL(""), sql.SQL("") if k else sql.SQL(""), sql.SQL("") if l else sql.SQL(""), sql.SQL("") if m else sql.SQL(""), sql.SQL("") if n else sql.SQL(""), sql.SQL("") if o else sql.SQL("")), tuple[int])


def same(text: LiteralString) -> LiteralString:
    return text


def argument(a: Literal["", " "], b: Literal["", " "], c: Literal["", " "], d: Literal["", " "], e: Literal["", " "], f: Literal["", " "], g: Literal["", " "], h: Literal["", " "], i: Literal["", " "], j: Literal["", " "], k: Literal["", " "], l: Literal["", " "], m: Literal["", " "]) -> list[tuple[int]]:
    # error: [dynamic-query] "query has over 4096 variants, more than max-query-variants (64), so it is not checked"
    return fetch_all("SELECT 1" + same(a + b + c + d + e + f + g + h + i + j + k + l + m), tuple[int])
```

## A `max-query-variants` over 4096 raises the limit

```toml
[tool.sqlty]
max-query-variants = 5000

[tool.sqlty.rules]
dynamic-query = "warn"
```

```python
from typing import Annotated, Literal, LiteralString

from psycopg import sql

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString | sql.Composable, SQL], form: type[T], /) -> list[T]: ...


def find(f0: bool, f1: bool, f2: bool, f3: bool, f4: bool, f5: bool, f6: bool, f7: bool, f8: bool, f9: bool, f10: bool, f11: bool, f12: bool) -> list[tuple[int]]:
    query = "SELECT id FROM foos WHERE TRUE"
    if f0:
        query += " AND n = 0"
    if f1:
        query += " AND n = 1"
    if f2:
        query += " AND n = 2"
    if f3:
        query += " AND n = 3"
    if f4:
        query += " AND n = 4"
    if f5:
        query += " AND n = 5"
    if f6:
        query += " AND n = 6"
    if f7:
        query += " AND n = 7"
    if f8:
        query += " AND n = 8"
    if f9:
        query += " AND n = 9"
    if f10:
        query += " AND n = 10"
    if f11:
        query += " AND n = 11"
    if f12:
        query += " AND n = 12"
    # error: [dynamic-query] "query has over 5000 variants, more than max-query-variants (5000), so it is not checked"
    return fetch_all(query, tuple[int])
```

## Unpacked literals are followed

```python
from db import fetch_all


def find(flag: bool) -> list[tuple[int]]:
    if flag:
        column, table = "n", "foos"
    else:
        [column, table] = ["foo", "foos"]
    # error: [column-type-mismatch] "(variant: line 8)"
    return fetch_all("SELECT " + column + " FROM " + table, tuple[int])
```

## A call inside a loop, try or with block reads the paths before it

```python
import contextlib

from db import fetch_all


def find(flag: bool, ids: list[int]) -> None:
    column = "foo" if flag else "id"
    for _ in ids:
        # error: [column-type-mismatch] "(variant: line 7)"
        fetch_all("SELECT " + column + " FROM foos", tuple[int])
    try:
        pass
    except ValueError:
        # error: [column-type-mismatch] "(variant: line 7)"
        fetch_all("SELECT " + column + " FROM foos", tuple[int])
    with contextlib.suppress(ValueError):
        # error: [column-type-mismatch] "(variant: line 7)"
        fetch_all("SELECT " + column + " FROM foos", tuple[int])
    if flag:
        pass
    # The `else` of `if flag` reads only the variant of `flag` false.
    elif fetch_all("SELECT " + column + " FROM foos", tuple[str]):  # error: [column-type-mismatch] "'id' infers int"
        pass
```

## Functions with arguments are followed

```python
from typing import Literal, LiteralString

from db import fetch_all


def column(name: Literal["id", "n"], quoted: bool = False) -> LiteralString:
    return name


def nullable(name: str) -> LiteralString:
    if name:
        return "foo"
    return "id"


def find() -> list[tuple[int]]:
    # error: [column-type-mismatch] "(variant: line 12)"
    rows = fetch_all("SELECT " + column("id") + ", " + nullable("x") + " FROM foos", tuple[int, int])
    return rows + fetch_all("SELECT " + column(name="n") + " FROM foos", tuple[int])
```

## More static values

```python
from typing import Literal, LiteralString

from db import fetch_all

COLUMNS = {"id": "id", "n": "n"}


def suffix(column: str = "id") -> LiteralString:
    return " ORDER BY " + column


def order(flag: bool) -> list[tuple[int]]:
    if flag:
        pass
    match flag:
        case True:
            pass
    return fetch_all("SELECT id FROM foos" + suffix(), tuple[int]) + fetch_all(
        "SELECT id FROM foos" + suffix(column="n"), tuple[int]
    )


def quoted(column: "Literal['id', 'foo']") -> list[tuple[int]]:
    # error: [column-type-mismatch] "(variant: line 23)"
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])


def matched(column: Literal["id", "foo", "n"]) -> list[tuple[int]]:
    match column:
        case "foo" | "x":
            return []
        case str() if not column:
            pass
        case "id":
            query = "SELECT id FROM foos"
    # `foo` returns before the call: `id` and `n` reach it.
    return fetch_all("SELECT " + column + " FROM foos", tuple[int])


def inside(column: Literal["id", "foo"]) -> list[tuple[int]]:
    match column:
        case "foo":
            pass
        case _:
            # The `case _` reads only the variant of `column` other than `"foo"`.
            return fetch_all("SELECT " + column + " FROM foos", tuple[int])
    return []


def select(column: str) -> LiteralString:
    return "SELECT " + column + " FROM foos"


def forwarded(flag: bool) -> list[tuple[int]]:
    # error: [column-type-mismatch] "'foo' infers str (variant: line"
    return fetch_all(select("foo" if flag else "id"), tuple[int])
```

## A `Literal` parameter in a psycopg composition

```python
from typing import Literal

from psycopg import sql

from db import fetch_all


def find(column: Literal["id", "foo"]) -> list[tuple[int]]:
    # error: [column-type-mismatch] "'foo' infers str (variant: line 8)"
    return fetch_all(sql.SQL("SELECT {} FROM foos").format(sql.Identifier(column)), tuple[int])
```
