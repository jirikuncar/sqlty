# Strip undoes rewrite

`rewrite` wraps each marked string and adds what the wrapper needs: imports and generated row,
parameter and JSON classes. `strip` takes all of it away again, so the code you wrote comes back
unchanged. Each case is a pair of blocks: the file you wrote with what `rewrite` makes of it, then that
output with what `strip` makes of it, the file you wrote.

```toml
[tool.sqlty]
schema = "schema.sql"
json-types = "typing.TypedDict"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT, prefs JSONB);
```

## Strings and their prefixes

A plain, a `u` and a t-string query lose their wrapper and the imports it needed.

```python
q = "--sql\nSELECT id::INTEGER FROM users"
r = u"--sql\nSELECT name::TEXT FROM users"
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# rewritten-file: r = SQL[tuple[str]](u"--sql\nSELECT name::TEXT FROM users")
```

```python
from sqlty import SQL
q = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
r = SQL[tuple[str]](u"--sql\nSELECT name::TEXT FROM users")
# stripped: q = "--sql\nSELECT id::INTEGER FROM users"
# stripped: r = u"--sql\nSELECT name::TEXT FROM users"
```

```python
user_id = 1
q = t"--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id = {user_id} AND name LIKE 'a%'"
# rewritten-file: from sqlty import SQLTemplate
# rewritten-file: user_id = 1
# rewritten-file: q = SQLTemplate[tuple[int, str]](t"--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id = {user_id} AND name LIKE 'a%'")
```

```python
from sqlty import SQLTemplate
user_id = 1
q = SQLTemplate[tuple[int, str]](t"--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id = {user_id} AND name LIKE 'a%'")
# stripped: user_id = 1
# stripped: q = t"--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id = {user_id} AND name LIKE 'a%'"
```

## Parameter classes

```python
by_id = "--sql\nSELECT name FROM users WHERE id = %(id)s"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByIdParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: by_id = SQL[tuple[str], ByIdParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
```

```python
import typing
from sqlty import SQL


# sqlty: generated
class ByIdParams(typing.TypedDict):
    id: int | None


by_id = SQL[tuple[str], ByIdParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# stripped: by_id = "--sql\nSELECT name FROM users WHERE id = %(id)s"
```

## JSON classes

```python
q = "--sql\nSELECT jsonb_build_object('id', id) AS doc FROM users"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Doc(typing.TypedDict):
# rewritten-file:     id: int
# rewritten-file:
# rewritten-file:
# rewritten-file: q = SQL[tuple[Doc]]("--sql\nSELECT jsonb_build_object('id', id) AS doc FROM users")
```

```python
import typing
from sqlty import SQL


# sqlty: generated
class Doc(typing.TypedDict):
    id: int


q = SQL[tuple[Doc]]("--sql\nSELECT jsonb_build_object('id', id) AS doc FROM users")
# stripped: q = "--sql\nSELECT jsonb_build_object('id', id) AS doc FROM users"
```

## Imports the file already has

Only the names `rewrite` added go away. A name the file imported itself, or one it uses, stays.

```python
from sqlty import UNTYPED; x = 1
q = "--sql\nSELECT 1::INTEGER AS n"
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty import UNTYPED; x = 1
# rewritten-file: q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER AS n")
```

```python
from sqlty import SQL
from sqlty import UNTYPED; x = 1
q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER AS n")
# stripped: from sqlty import UNTYPED; x = 1
# stripped: q = "--sql\nSELECT 1::INTEGER AS n"
```

```python
from typing import TYPE_CHECKING
if TYPE_CHECKING: pass; from sqlty import SQL
q = "--sql\nSELECT 1::INTEGER AS n"
# rewritten-file: from sqlty import SQL
# rewritten-file: from typing import TYPE_CHECKING
# rewritten-file: if TYPE_CHECKING: pass; from sqlty import SQL
# rewritten-file: q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER AS n")
```

```python
from sqlty import SQL
from typing import TYPE_CHECKING
if TYPE_CHECKING: pass; from sqlty import SQL
q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER AS n")
# stripped: from typing import TYPE_CHECKING
# stripped: if TYPE_CHECKING: pass; from sqlty import SQL
# stripped: q = "--sql\nSELECT 1::INTEGER AS n"
```

```python
import time
from datetime import datetime

q = "--sql\nSELECT now() AS t, now()::time AS tm, current_date AS d"
print(time.time(), datetime.now())
# rewritten-file: from sqlty import SQL
# rewritten-file: from datetime import date
# rewritten-file: from datetime import time as datetime_time
# rewritten-file: import time
# rewritten-file: from datetime import datetime
# rewritten-file:
# rewritten-file: q = SQL[tuple[datetime, datetime_time, date]]("--sql\nSELECT now() AS t, now()::time AS tm, current_date AS d")
# rewritten-file: print(time.time(), datetime.now())
```

```python
from sqlty import SQL
from datetime import date
from datetime import time as datetime_time
import time
from datetime import datetime

q = SQL[tuple[datetime, datetime_time, date]]("--sql\nSELECT now() AS t, now()::time AS tm, current_date AS d")
print(time.time(), datetime.now())
# stripped: import time
# stripped: from datetime import datetime
# stripped:
# stripped: q = "--sql\nSELECT now() AS t, now()::time AS tm, current_date AS d"
# stripped: print(time.time(), datetime.now())
```

## Row classes

```toml
[tool.sqlty]
schema = "schema.sql"
row-style = "dataclass"
```

`schema.sql`:

```sql
CREATE TYPE address AS (street TEXT, city TEXT, zip INT);
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
CREATE TABLE contacts (id INT PRIMARY KEY, home address NOT NULL, past address[]);
```

```python
from sqlty.drivers.psycopg import execute

users = "--sql\nSELECT id, name FROM users"
rows = execute(conn, users).fetchall()
# rewritten-file: import dataclasses
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: @dataclasses.dataclass
# rewritten-file: class UsersRow:
# rewritten-file:     id: int
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: users = SQL[UsersRow]("--sql\nSELECT id, name FROM users")
# rewritten-file: rows = execute(conn, users).fetchall()
```

```python
import dataclasses
from sqlty import SQL
from sqlty.drivers.psycopg import execute


# sqlty: generated
@dataclasses.dataclass
class UsersRow:
    id: int
    name: str



users = SQL[UsersRow]("--sql\nSELECT id, name FROM users")
rows = execute(conn, users).fetchall()
# stripped: from sqlty.drivers.psycopg import execute
# stripped:
# stripped: users = "--sql\nSELECT id, name FROM users"
# stripped: rows = execute(conn, users).fetchall()
```

```python
home = cur.execute("--sql\nSELECT home, past FROM contacts")
# rewritten-file: import dataclasses
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: @dataclasses.dataclass
# rewritten-file: class Address:
# rewritten-file:     street: str | None
# rewritten-file:     city: str | None
# rewritten-file:     zip: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: home = cur.execute(SQL[tuple[Address, list[Address] | None]]("--sql\nSELECT home, past FROM contacts"))
```

```python
import dataclasses
from sqlty import SQL


# sqlty: generated
@dataclasses.dataclass
class Address:
    street: str | None
    city: str | None
    zip: int | None


home = cur.execute(SQL[tuple[Address, list[Address] | None]]("--sql\nSELECT home, past FROM contacts"))
# stripped: home = cur.execute("--sql\nSELECT home, past FROM contacts")
```

## Import styles

`strip` finds the wrapper in the spelling `import-style` sets, and removes the import line that spelling added.

### Aliased import

```toml
[tool.sqlty]
import-style = "from sqlty import SQL as Q"
```

```python
q = "--sql\nSELECT id::INTEGER FROM users"
# rewritten-file: from sqlty import SQL as Q
# rewritten-file: q = Q[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
```

```python
from sqlty import SQL as Q
q = Q[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# stripped: q = "--sql\nSELECT id::INTEGER FROM users"
```

### Module import

```toml
[tool.sqlty]
import-style = "import sqlty"
```

```python
q = "--sql\nSELECT id::INTEGER FROM users"
# rewritten-file: import sqlty
# rewritten-file: q = sqlty.SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
```

```python
import sqlty
q = sqlty.SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# stripped: q = "--sql\nSELECT id::INTEGER FROM users"
```

### Module alias

```toml
[tool.sqlty]
import-style = "import sqlty as sy"
```

```python
q = "--sql\nSELECT id::INTEGER FROM users"
# rewritten-file: import sqlty as sy
# rewritten-file: q = sy.SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
```

```python
import sqlty as sy
q = sy.SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# stripped: q = "--sql\nSELECT id::INTEGER FROM users"
```

## JSON values

```toml
[tool.sqlty]
json-types = "sqlty.JSON"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE events (id SERIAL PRIMARY KEY, data JSONB NOT NULL);
```

```python
q = "--sql\nSELECT id, data FROM events"
# rewritten-file: import sqlty
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[int, sqlty.JSON]]("--sql\nSELECT id, data FROM events")
```

```python
import sqlty
from sqlty import SQL
q = SQL[tuple[int, sqlty.JSON]]("--sql\nSELECT id, data FROM events")
# stripped: q = "--sql\nSELECT id, data FROM events"
```
