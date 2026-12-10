# Query variant conditions

A query built from two branches on the same condition is checked only in the variants an
input can reach: `a` and `b` below are both bound by `if` on one test, so `SELECT id` always
meets ` FROM foos` and `SELECT 1 AS id` always meets the empty string. When something between
the two branches can change what the test reads, the second branch is independent of the
first and the mismatched combination `SELECT id` (without a table) is checked too.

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

## A condition nothing changes holds for both branches

Statements that read the test, rebind other names, or call something that cannot reach it
leave the two branches tied together: only `SELECT id FROM foos` and `SELECT 1 AS id` exist.

```python
from db import fetch_all


def n_pass(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    pass
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])


def n_print_n(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    print(n)
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])


def n_m_n(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    m = n
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])


def o_on_other_on_1(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    other.on = 1
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])


def check_pass(n, o, xs, t):
    if check():
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    pass
    if check():
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])


def o_on_toggle_o(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    toggle(o)
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])


def o_on_x_o_toggle(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    x = o.toggle()
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])


def lambda_n_1_pass(n, o, xs, t):
    if (lambda: (n := 1)):
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    pass
    if (lambda: (n := 1)):
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])


def n_x_for_x_in_xs_if_lambda_n_1(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    [x for x in xs if (lambda: (n := 1))]
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])


def n_join_xs(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    ' '.join(xs)
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error:
    return fetch_all(a + b, tuple[int])
```

## A condition that is rebound or mutated no longer holds

Each function changes the test between the branches by assignment, deletion, a method call
on it, a walrus or a loop target, so the crossed query `SELECT id` is checked and reported.

```python
from db import fetch_all


def n_n_0(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    n = 0
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def n_n_1(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    n -= 1
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def n_n_m_t(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    n, m = t
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def n_del_n(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    del n
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def o_on_o_on_not_o_on(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    o.on = not o.on
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def o_on_o_on_1(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    o.on += 1
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def o_on_del_o_on(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    del o.on
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def o_on_o_toggle(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    o.toggle()
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def o_inner_on_o_inner_reset(n, o, xs, t):
    if o.inner.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    o.inner.reset()
    if o.inner.on:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def xs_xs_append_1(n, o, xs, t):
    if xs:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    xs.append(1)
    if xs:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def xs_xs_0_1(n, o, xs, t):
    if xs:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    xs[0] = 1
    if xs:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def xs_del_xs_0(n, o, xs, t):
    if xs:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    del xs[0]
    if xs:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def xs_xs_0_name_1(n, o, xs, t):
    if xs:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    xs[0].name = 1
    if xs:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def n_n_x_for_x_in_xs(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    [(n := x) for x in xs]
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def n_o_pass(n, o, xs, t):
    if (n := o()):
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    pass
    if (n := o()):
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def n_for_o_on_n_in_t_pass(n, o, xs, t):
    if n:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    for o.on, n in t: pass
    if n:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def o_on_with_t_as_o_on_pass(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    with t as o.on: pass
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def xs_xs_items_clear(n, o, xs, t):
    if xs:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    xs.items().clear()
    if xs:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def o_on_if_n_o_on_1(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    if n: o.on = 1
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def o_on_o_inner_0_on_1(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    o.inner[0].on = 1
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


def lambda_n_1_and_m_n_pass(n, o, xs, t):
    if (lambda: (n := 1)) and (m := n):
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    pass
    if (lambda: (n := 1)) and (m := n):
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])
```

## An awaited condition never holds

An `await` can run anything, so the branches are independent even when the test is not
rebound, and an `await` between the branches does the same for a test that is.

```python
from db import fetch_all


async def await_o_get_pass(n, o, xs, t):
    if await o.get():
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    pass
    if await o.get():
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


async def await_o_pass(n, o, xs, t):
    if await o:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    pass
    if await o:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])


async def o_on_await_o_refresh(n, o, xs, t):
    if o.on:
        a = "SELECT id"
    else:
        a = "SELECT 1 AS id"
    await o.refresh()
    if o.on:
        b = " FROM foos"
    else:
        b = ""
    # error: [unknown-column]
    return fetch_all(a + b, tuple[int])
```

## A variadic Literal names the line of its parameter

A variant read from the annotation of `*args` is reported on the line where the parameter name is,
not where the `*` is.

```python
from typing import Literal

from db import fetch_all


def find(*
         args: Literal["id", "nope"]):
    # error: [unknown-column] "(variant: line 7)"
    return fetch_all("SELECT " + args + " FROM foos", tuple[int])


def find_known(*
               names: Literal["id", "n"]):
    # error:
    return fetch_all("SELECT " + names + " FROM foos", tuple[int])
```
