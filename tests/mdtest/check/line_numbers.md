# Line numbers in large files

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email VARCHAR(255),
    created_at TIMESTAMP DEFAULT NOW()
);

CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id),
    total NUMERIC(10, 2) NOT NULL,
    status TEXT DEFAULT 'pending',
    created_at TIMESTAMP DEFAULT NOW()
);
```
```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Diagnostics after many plain strings keep their line

```python
a = "one"
b = "two"
c = "three"
# error: [inline-sql-comment]
q = "--sql SELECT id FROM users"
```

## Columns

A range after `error` asserts the columns a diagnostic underlines: the first, and
the one after the last, counted in characters from 1. Editors underline the same.
A row type check underlines the row type, and characters before the span count once.
An unknown table, column or function is underlined where it is written, in whichever
string of the query it is, or in a multi-line one; written with escapes it underlines the
escapes. A cast to an unknown type is about the cast, which has no position of its own, so
the strings are underlined. A multi-line call reports on its first line, and an unused
suppression underlines the comment.

```python
from sqlty import SQL

# error[9:19]: [narrow-type]
a = SQL[tuple[int]]("--sql\nSELECT 'é'::TEXT")
# error[15:25]: [narrow-type]
b = ("é", SQL[tuple[int]]("--sql\nSELECT 1.5::REAL"))
# error[+1.22:+1.26]: [unknown-column]
c = SQL[tuple[int]]("--sql\nSELECT "
                    "nope FROM users")
# error[+2.6:+2.13]: [unknown-table]
d = SQL[tuple[int]]("""--sql
SELECT id
FROM missing""")
# error[40:47]: [unknown-column]
e = SQL[tuple[int]]("--sql\nSELECT id, \x6eope FROM users")
# error[21:44]: [unknown-type]
f = SQL[tuple[int]]("--sql\nSELECT 1::mood")
# error[+1.5:+1.15]: [narrow-type]
g = SQL[
    tuple[int]
](
    """--sql
SELECT 1.5::REAL"""
)
x = 1  # sqlty: ignore[unknown-column]  # error[8:39]: [unused-ignore]
```
