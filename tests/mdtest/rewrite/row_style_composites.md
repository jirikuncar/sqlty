# Composite row types

With `row-style`, a composite column is read as a class named after its type.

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

## One class per composite type

A composite column gets a class named after its type, shared by every query of the file
that reads it as a `tuple`, whichever way the query is run: `register_composite` builds it
in psycopg, one class per type. Nested composites and arrays of them are typed the same way.

`schema.sql`:

```sql
CREATE TYPE address AS (street TEXT, city TEXT, zip INT);
CREATE TYPE person AS (name TEXT, home address);
CREATE TABLE contacts (id INT PRIMARY KEY, home address NOT NULL, work address, past address[], who person);
```

```python
from sqlty import SQL
from sqlty.drivers.psycopg import execute

GET = "--sql\nSELECT id, home, work, past, who FROM contacts"
rows = execute(conn, GET).fetchall()
home = cur.execute("--sql\nSELECT home FROM contacts")
wrapped = SQL[tuple[tuple[str | None, str | None, int | None] | None]]("--sql\nSELECT work FROM contacts")
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Address(typing.NamedTuple):
# rewritten-file:     street: str | None
# rewritten-file:     city: str | None
# rewritten-file:     zip: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Person(typing.NamedTuple):
# rewritten-file:     name: str | None
# rewritten-file:     home: Address | None
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class GetRow(typing.NamedTuple):
# rewritten-file:     id: int
# rewritten-file:     home: Address
# rewritten-file:     work: Address | None
# rewritten-file:     past: list[Address] | None
# rewritten-file:     who: Person | None
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: GET = SQL[GetRow]("--sql\nSELECT id, home, work, past, who FROM contacts")
# rewritten-file: rows = execute(conn, GET).fetchall()
# rewritten-file: home = cur.execute(SQL[tuple[Address]]("--sql\nSELECT home FROM contacts"))
# rewritten-file: wrapped = SQL[tuple[Address | None]]("--sql\nSELECT work FROM contacts")
```

### `check` accepts the classes

```python
import typing

from sqlty import SQL


# sqlty: generated
class Address(typing.NamedTuple):
    street: str | None
    city: str | None
    zip: int | None


home = SQL[tuple[Address, list[Address] | None]]("--sql\nSELECT home, past FROM contacts")
# error:
```

### `check --fix` reuses a class when a query changes, under its own name

```python
import typing

from sqlty import SQL
from sqlty.drivers.psycopg import execute


Address = None


# sqlty: generated
class Address2(typing.NamedTuple):
    street: str | None
    city: str | None
    zip: int | None


# sqlty: generated
class GetRow(typing.NamedTuple):
    id: int


GET = SQL[GetRow]("--sql\nSELECT id, work FROM contacts")
rows = execute(conn, GET).fetchall()
# fixed: import typing
# fixed:
# fixed: from sqlty import SQL
# fixed: from sqlty.drivers.psycopg import execute
# fixed:
# fixed:
# fixed: Address = None
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class Address2(typing.NamedTuple):
# fixed:     street: str | None
# fixed:     city: str | None
# fixed:     zip: int | None
# fixed:
# fixed:
# fixed: # sqlty: generated
# fixed: class GetRow(typing.NamedTuple):
# fixed:     id: int
# fixed:     work: Address2 | None
# fixed:
# fixed:
# fixed: GET = SQL[GetRow]("--sql\nSELECT id, work FROM contacts")
# fixed: rows = execute(conn, GET).fetchall()
```

### Each style

```toml
[tool.sqlty]
row-style = "pydantic"
```

```python
from sqlty.drivers.psycopg import execute

GET = "--sql\nSELECT home FROM contacts"
rows = execute(conn, GET).fetchall()
# rewritten-file: import pydantic
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Address(pydantic.BaseModel):
# rewritten-file:     street: str | None
# rewritten-file:     city: str | None
# rewritten-file:     zip: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class GetRow(pydantic.BaseModel):
# rewritten-file:     home: Address
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: GET = SQL[GetRow]("--sql\nSELECT home FROM contacts")
# rewritten-file: rows = execute(conn, GET).fetchall()
```

### A composite whose field names cannot be fields keeps its `tuple`

`schema.sql`:

```sql
CREATE TYPE pair AS (count INT, "class" TEXT);
CREATE TABLE t (p pair);
```

```python
q = cur.execute("--sql\nSELECT p FROM t")
# rewritten-file: from sqlty import SQL
# rewritten-file: q = cur.execute(SQL[tuple[tuple[int | None, str | None] | None]]("--sql\nSELECT p FROM t"))
```

### A name already taken, and items it leaves alone

```python
from sqlty import SQL

Address = None
home = cur.execute("--sql\nSELECT home FROM contacts")
mine = SQL[tuple[tuple[str, str, int]]]("--sql\nSELECT home FROM contacts")
broken = SQL[tuple[tuple[int]]]("--sql\nSELEC home")
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Address2(typing.NamedTuple):
# rewritten-file:     street: str | None
# rewritten-file:     city: str | None
# rewritten-file:     zip: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: Address = None
# rewritten-file: home = cur.execute(SQL[tuple[Address2]]("--sql\nSELECT home FROM contacts"))
# rewritten-file: mine = SQL[tuple[tuple[str, str, int]]]("--sql\nSELECT home FROM contacts")
# rewritten-file: broken = SQL[tuple[tuple[int]]]("--sql\nSELEC home")
```

### A composite field typed by an override, and a JSON field

A composite with a JSON field keeps its `tuple`.

```toml
[tool.sqlty]
row-style = "pydantic"

[tool.sqlty.types]
ADDRESS = "str"
```

`schema.sql`:

```sql
CREATE TYPE address AS (street TEXT);
CREATE TYPE person AS (name TEXT, home address);
CREATE TYPE doc AS (body JSONB);
CREATE TABLE t (who person, d doc);
```

```python
x = cur.execute("--sql\nSELECT who, d FROM t")
# rewritten-file: import pydantic
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Person(pydantic.BaseModel):
# rewritten-file:     name: str | None
# rewritten-file:     home: str | None
# rewritten-file:
# rewritten-file:
# rewritten-file: x = cur.execute(SQL[tuple[Person | None, tuple[typing.Any | None] | None]]("--sql\nSELECT who, d FROM t"))
```
