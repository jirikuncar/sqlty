# Query variant conditions

Two branches on one condition are checked only in the variants an input can reach, unless
something between them can change the condition: then the crossed `SELECT id` is checked too.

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

Reading the test, rebinding other names or calling what cannot reach it keep the branches tied.

```python
from db import fetch_all

def n_pass(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    pass
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:

def n_print_n(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    print(n)
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:

def n_m_n(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    m = n
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:

def o_on_other_on_1(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    other.on = 1
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:

def check_pass(n, o, xs, t):
    if check(): a = "SELECT id"
    else: a = "SELECT 1 AS id"
    pass
    if check(): b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:

def o_on_toggle_o(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    toggle(o)
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:

def o_on_x_o_toggle(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    x = o.toggle()
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:

def lambda_n_1_pass(n, o, xs, t):
    if (lambda: (n := 1)): a = "SELECT id"
    else: a = "SELECT 1 AS id"
    pass
    if (lambda: (n := 1)): b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:

def n_x_for_x_in_xs_if_lambda_n_1(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    [x for x in xs if (lambda: (n := 1))]
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:

def n_join_xs(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    ' '.join(xs)
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error:
```

## A condition that is rebound or mutated no longer holds

Assignment, deletion, a method call, a walrus or a loop target on the test untie the branches.

```python
from db import fetch_all

def n_n_0(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    n = 0
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def n_n_1(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    n -= 1
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def n_n_m_t(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    n, m = t
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def n_del_n(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    del n
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def o_on_o_on_not_o_on(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    o.on = not o.on
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def o_on_o_on_1(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    o.on += 1
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def o_on_del_o_on(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    del o.on
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def o_on_o_toggle(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    o.toggle()
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def o_inner_on_o_inner_reset(n, o, xs, t):
    if o.inner.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    o.inner.reset()
    if o.inner.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def xs_xs_append_1(n, o, xs, t):
    if xs: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    xs.append(1)
    if xs: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def xs_xs_0_1(n, o, xs, t):
    if xs: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    xs[0] = 1
    if xs: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def xs_del_xs_0(n, o, xs, t):
    if xs: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    del xs[0]
    if xs: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def xs_xs_0_name_1(n, o, xs, t):
    if xs: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    xs[0].name = 1
    if xs: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def n_n_x_for_x_in_xs(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    [(n := x) for x in xs]
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def n_o_pass(n, o, xs, t):
    if (n := o()): a = "SELECT id"
    else: a = "SELECT 1 AS id"
    pass
    if (n := o()): b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def n_for_o_on_n_in_t_pass(n, o, xs, t):
    if n: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    for o.on, n in t: pass
    if n: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def o_on_with_t_as_o_on_pass(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    with t as o.on: pass
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def xs_xs_items_clear(n, o, xs, t):
    if xs: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    xs.items().clear()
    if xs: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def o_on_if_n_o_on_1(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    if n: o.on = 1
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def o_on_o_inner_0_on_1(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    o.inner[0].on = 1
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

def lambda_n_1_and_m_n_pass(n, o, xs, t):
    if (lambda: (n := 1)) and (m := n): a = "SELECT id"
    else: a = "SELECT 1 AS id"
    pass
    if (lambda: (n := 1)) and (m := n): b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]
```

## An awaited condition never holds

An `await` can run anything, in the test or between the branches, so the branches are untied.

```python
from db import fetch_all

async def await_o_get_pass(n, o, xs, t):
    if await o.get(): a = "SELECT id"
    else: a = "SELECT 1 AS id"
    pass
    if await o.get(): b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

async def await_o_pass(n, o, xs, t):
    if await o: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    pass
    if await o: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]

async def o_on_await_o_refresh(n, o, xs, t):
    if o.on: a = "SELECT id"
    else: a = "SELECT 1 AS id"
    await o.refresh()
    if o.on: b = " FROM foos"
    else: b = ""
    return fetch_all(a + b, tuple[int])  # error: [unknown-column]
```

## A variadic Literal names the line of its parameter

A variant read from the annotation of `*args` is reported on the line of the parameter name.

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
