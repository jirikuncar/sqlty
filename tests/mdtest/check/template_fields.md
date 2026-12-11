# t-string fields

Which t-string fields sqlty reads as part of a query, and the field
`tstring-skipped` names when it can't.

T-strings parse from Python 3.14 (`r[hosts.python.versions]`, syntax row), so the file is read at 3.14.

```toml
[tool.sqlty]
python-version = "3.14"
```

## Wire format specs and other specs

`:s`, `:b` and `:t` are placeholders without psycopg imported too. Any other spec changes
the SQL.

```python
from sqlty import SQLTemplate

user_id = 1
q = SQLTemplate[tuple[int]](t"--sql\nSELECT id::INTEGER FROM users WHERE id = {user_id:s} OR id = {user_id:t}")
# error: [tstring-skipped] "the field {user_id:>10} changes the SQL"
r = t"--sql\nSELECT id::INTEGER FROM users WHERE id = {user_id:>10}"
# error: [tstring-skipped] "the field {user_id:{width}} changes the SQL"
s = t"--sql\nSELECT id::INTEGER FROM users WHERE id = {user_id:{width}}"
# error: [tstring-skipped] "the field {user_id=} changes the SQL"
u = t"--sql\nSELECT id::INTEGER FROM users WHERE id = {user_id=}"
```

## psycopg identifiers and snippets

An identifier is read in a statement that returns no rows. A snippet is inlined when it names
a template assigned once at module level; its fields are read the same way.

```python
import psycopg
from sqlty import SQLTemplate
from sqlty.drivers.psycopg import execute

table = "users"
column = "id"
user_id = 1
by_id = t"id = {user_id}"
by_column = t"{column:i} = {user_id}"
twice = t"id = 1"
twice = t"id = 2"
looped = t"id = {looped:q}"
plain = "id = 1"
a = t"--sql\nUPDATE {table:i} SET name = 'x' WHERE id = {user_id}"
b = t"--sql\nDELETE FROM {table:i} WHERE id = {user_id}"
c = t"--sql\nNOTIFY {table:i}, {user_id:l}"
# error: [tstring-skipped] "the field {table:i} changes the SQL"
d = t"--sql\nDELETE FROM {table:i} WHERE id = {user_id} RETURNING id"
# error: [tstring-skipped] "the field {table:i} changes the SQL"
e = t"--sql\nSELECT id::INTEGER FROM {table:i}"
f = SQLTemplate[tuple[int]](t"--sql\nSELECT id::INTEGER FROM users WHERE {by_id:q}")
# error: [tstring-skipped] "the field {by_column:q} changes the SQL"
g = t"--sql\nSELECT id::INTEGER FROM users WHERE {by_column:q}"
# error: [tstring-skipped] "the field {twice:q} changes the SQL"
h = t"--sql\nSELECT id::INTEGER FROM users WHERE {twice:q}"
# error: [tstring-skipped] "the field {looped:q} changes the SQL"
i = t"--sql\nSELECT id::INTEGER FROM users WHERE {looped:q}"
# error: [tstring-skipped] "the field {plain:q} changes the SQL"
j = t"--sql\nSELECT id::INTEGER FROM users WHERE {plain:q}"
```

## Field values

psycopg sends each field's value as a parameter, so a value of the wrong type
is reported like one passed to a driver call.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, born DATE);
```

```python
from datetime import date

from sqlty import SQLTemplate


def find(user_id: int, born: date) -> None:
    a = SQLTemplate[tuple[str]](t"--sql\nSELECT name FROM users WHERE name LIKE 'a%' AND id = {user_id} AND born > {born:b}")
    # error: [param-type-mismatch] "parameter 1 expects int, got datetime.date"
    b = SQLTemplate[tuple[str]](t"--sql\nSELECT name FROM users WHERE id = {born}")
    # error: [param-type-mismatch] "parameter 2 is not nullable, got None"
    c = t"--sql\nINSERT INTO users (id, name) VALUES ({user_id}, {None})"
    # error: [tstring-skipped] "the field {user_id!r} changes the SQL"
    d = SQLTemplate[tuple[str]](t"--sql\nSELECT name FROM users WHERE id = {user_id!r}")
```
