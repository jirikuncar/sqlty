# Functions, types and syntax

`unknown-function`, `unknown-type` and `unsupported-syntax` say why a result column is untyped; a function or type the schema defines is known.

## With a schema

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
cross-join = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, team_id INTEGER, "Mixed" TEXT, shape RASTER);
CREATE TABLE teams (id INTEGER PRIMARY KEY, title TEXT);
CREATE TABLE orders (id INTEGER, user_id INTEGER, total NUMERIC(10, 2));
```

### Enabled rules

```toml
[tool.sqlty.rules]
unknown-table = "error"
unknown-column = "error"
ambiguous-column = "error"
unknown-function = "error"
unknown-type = "error"
unsupported-syntax = "error"
select-star = "ignore"
```

#### Functions, types and syntax

```python
from typing import Annotated, LiteralString
from sqlty import SQL

# error: [unknown-function] "function `frobnicate` is not known to sqlty"
f1 = SQL[tuple[int]]("--sql\nSELECT frobnicate(id) FROM users")
# error: [unknown-type] "type `mood` has no Python type"
f2 = SQL[tuple[str]]("--sql\nSELECT name::mood FROM users")
# error: [unknown-type] "column `users.shape` has type `RASTER`"
f3 = SQL[tuple[str]]("--sql\nSELECT shape FROM users")
# error: [unsupported-syntax] "expression `1 OPERATOR(pg_catalog.+) 1` is not typed"
f4 = SQL[tuple[object]]("--sql\nSELECT 1 OPERATOR(pg_catalog.+) 1")

# A call in `WHERE`, `JOIN ... ON`, `ORDER BY` or a subquery is reported too. A built-in sqlty types, such as `lower`, is not.
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o1 = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE frobnicate(id)")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o2 = SQL[tuple[int]]("--sql\nSELECT u.id FROM users u JOIN orders o ON o.user_id = u.id AND frobnicate(o.id)")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o3 = SQL[tuple[int]]("--sql\nSELECT id FROM users ORDER BY frobnicate(id)")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o4 = SQL[tuple[int]]("--sql\nSELECT id FROM users u WHERE EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.id AND frobnicate(o.id))")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o5 = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE lower(frobnicate(name)) = 'a'")
o6 = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE lower(name) = 'a' ORDER BY coalesce(team_id, 0)")

def fetch_value[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...

# error: [unknown-column] "column `nope` does not exist in `users`"
h1 = fetch_value("SELECT nope FROM users", int)
h2 = fetch_value("SELECT id FROM users", int)

x1 = SQL[tuple[int]]("--sql\nSELECT nope FROM users")  # sqlty: ignore[unknown-column]
x2 = SQL[tuple[int]]("--sql\nSELECT nope FROM missing")  # sqlty: ignore
```

## Functions and types the schema defines

`unknown-function` and `unknown-type` only fire for names the schema does not
define: functions from `CREATE FUNCTION`, and enums, domains and composite types
from `CREATE TYPE` / `CREATE DOMAIN`, are known.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.rules]
unknown-function = "error"
unknown-type = "error"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TYPE mood AS ENUM ('happy', 'sad');
CREATE DOMAIN percent AS INTEGER CHECK (VALUE BETWEEN 0 AND 100);
CREATE TYPE address AS (street TEXT, zip TEXT);
CREATE FUNCTION add_one(x INTEGER) RETURNS INTEGER LANGUAGE sql AS 'SELECT x + 1';
CREATE FUNCTION user_ids() RETURNS SETOF INTEGER LANGUAGE sql AS 'SELECT id FROM users';
CREATE FUNCTION opaque() LANGUAGE sql AS 'SELECT 1';
```

```python
import typing
from sqlty import SQL

# error:
a = SQL[tuple[int | None]]("--sql\nSELECT add_one(id) FROM users")
# error:
b = SQL[tuple[typing.Literal['happy', 'sad']]]("--sql\nSELECT 'happy'::mood")
# error:
c = SQL[tuple[int]]("--sql\nSELECT id::percent FROM users")
# error:
d = SQL[tuple[int | None]]("--sql\nSELECT user_ids()")
# error:
e = SQL[tuple[tuple[str | None, str | None]]]("--sql\nSELECT ROW('a', 'b')::address")
# error:
f = SQL[tuple[object]]("--sql\nSELECT opaque()")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
g = SQL[tuple[int]]("--sql\nSELECT frobnicate(id) FROM users")
# error: [unknown-type] "type `shape` has no Python type"
h = SQL[tuple[int]]("--sql\nSELECT id::shape FROM users")
```
