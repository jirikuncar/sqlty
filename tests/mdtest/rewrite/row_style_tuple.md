# Queries that keep their tuple

With `row-style`, a query keeps `SQL[tuple[...]]` when a class would not be built as a row: the
query is run another way, its columns have no field names or the class could not hold the row.

```toml
[tool.sqlty]
row-style = "namedtuple"
param-types = false
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
```

## A query that keeps its `tuple`

### Also run by a driver method

`cursor.execute` returns tuples, whatever the row type says.

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
cur.execute(users)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
# rewritten-file: cur.execute(users)
```

### Also run by SQLAlchemy `text()`

`execute(text(query))` returns SQLAlchemy rows, whatever the row type says.

```python
from sqlalchemy import text
from sqlty.drivers.sqlalchemy import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users)
conn.execute(text(users))
# rewritten-file: from sqlalchemy import text
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.sqlalchemy import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users)
# rewritten-file: conn.execute(text(users))
```

### Passed to another function

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
log(users)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
# rewritten-file: log(users)
```

### Run by a helper that returns one value

```python
from sqlty.drivers.psycopg import scalar

count = "--sql\nSELECT count(*) AS n FROM users"
n = scalar(conn, count)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import scalar
# rewritten-file:
# rewritten-file: count = SQL[tuple[int]]("--sql\nSELECT count(*) AS n FROM users")
# rewritten-file: n = scalar(conn, count)
```

### Not run

```python
users = "--sql\nSELECT id, name FROM users"
# rewritten-file: from sqlty import SQL
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
```

### Columns without a field name

```python
from sqlty.drivers.psycopg import execute

counts = "--sql\nSELECT count(*), max(id) FROM users"
same = "--sql\nSELECT id, id FROM users"
private = "--sql\nSELECT id AS _id FROM users"
methods = "--sql\nSELECT id AS index FROM users"
execute(conn, counts)
execute(conn, same)
execute(conn, private)
execute(conn, methods)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: counts = SQL[tuple[int, int | None]]("--sql\nSELECT count(*), max(id) FROM users")
# rewritten-file: same = SQL[tuple[int, int]]("--sql\nSELECT id, id FROM users")
# rewritten-file: private = SQL[tuple[int]]("--sql\nSELECT id AS _id FROM users")
# rewritten-file: methods = SQL[tuple[int]]("--sql\nSELECT id AS index FROM users")
# rewritten-file: execute(conn, counts)
# rewritten-file: execute(conn, same)
# rewritten-file: execute(conn, private)
# rewritten-file: execute(conn, methods)
```

### Named by an annotated or unpacked target

```python
from sqlty.drivers.psycopg import execute

users: str = "--sql\nSELECT id, name FROM users"
first, second = "--sql\nSELECT id FROM users", "--sql\nSELECT name FROM users"
pending: str
rows = execute(conn, users, prepare=True).fetchall()
execute(conn, first)
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class UsersRow(typing.NamedTuple):
# rewritten-file:     id: int
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: users: str = SQL[UsersRow]("--sql\nSELECT id, name FROM users")
# rewritten-file: first, second = SQL[tuple[int]]("--sql\nSELECT id FROM users"), SQL[tuple[str]]("--sql\nSELECT name FROM users")
# rewritten-file: pending: str
# rewritten-file: rows = execute(conn, users, prepare=True).fetchall()
# rewritten-file: execute(conn, first)
```

### Already wrapped

A query you wrapped keeps the row type you gave it.

```python
from sqlty import SQL
from sqlty.drivers.psycopg import execute

users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
rows = execute(conn, users).fetchall()
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
```

### Assigned more than once

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
if debug:
    users = "--sql\nSELECT id, name FROM users ORDER BY id"
rows = execute(conn, users).fetchall()
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: if debug:
# rewritten-file:     users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users ORDER BY id")
# rewritten-file: rows = execute(conn, users).fetchall()
```

### A Pydantic model's own names

```toml
[tool.sqlty]
row-style = "pydantic"
```

```python
from sqlty.drivers.psycopg import execute

config = "--sql\nSELECT id AS model_config FROM users"
json = "--sql\nSELECT name AS json FROM users"
execute(conn, config)
execute(conn, json)
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: config = SQL[tuple[int]]("--sql\nSELECT id AS model_config FROM users")
# rewritten-file: json = SQL[tuple[str]]("--sql\nSELECT name AS json FROM users")
# rewritten-file: execute(conn, config)
# rewritten-file: execute(conn, json)
```

### A type Pydantic cannot validate

```toml
[tool.sqlty]
row-style = "pydantic"
driver = "psycopg"
```

`schema.sql`:

```sql
CREATE TABLE bookings (id INTEGER PRIMARY KEY, during int4range NOT NULL, at TIMESTAMP NOT NULL);
```

```python
from sqlty.drivers.psycopg import execute

spans = "--sql\nSELECT id, during FROM bookings"
times = "--sql\nSELECT id, at FROM bookings"
execute(conn, spans)
execute(conn, times)
# rewritten-file: import datetime
# rewritten-file: import psycopg.types.range
# rewritten-file: import pydantic
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class TimesRow(pydantic.BaseModel):
# rewritten-file:     id: int
# rewritten-file:     at: datetime.datetime
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: spans = SQL[tuple[int, psycopg.types.range.Range[int]]]("--sql\nSELECT id, during FROM bookings")
# rewritten-file: times = SQL[TimesRow]("--sql\nSELECT id, at FROM bookings")
# rewritten-file: execute(conn, spans)
# rewritten-file: execute(conn, times)
```

## `tuple`, the default, writes no class

```toml
[tool.sqlty]
row-style = "tuple"
```

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file: users = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
```
