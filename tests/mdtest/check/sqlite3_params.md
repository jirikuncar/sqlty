# Check arguments of sqlite3 execute calls

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER);
```

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

## Positional and named parameters

```python
import sqlite3
from datetime import date

# Positional parameters
# A `str` or `bytes` is a sequence to sqlite3, one parameter per item, so only its length is
# wrong; a number or a date as the parameters is rejected. SQLite columns hold any type, so a
# `bytes` or `date` for an `INTEGER` column is not reported, but NULL for `NOT NULL` and the counts are.
conn = sqlite3.connect("app.db")
cur = conn.cursor()
cur.execute("SELECT id FROM users WHERE id = ?", (1,))
cur.execute("SELECT id FROM users WHERE id = ?", (b"1",))
conn.execute("SELECT id FROM users WHERE id = ?", (date(2020, 1, 1),))
# error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
conn.execute("SELECT id FROM users WHERE id = ? AND age = ?", (1,))
# error: [param-type-mismatch] "parameter 2 is not nullable, got None"
conn.execute("INSERT INTO users (id, name) VALUES (?, ?)", (1, None))
# error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
conn.executemany("INSERT INTO users (id, name) VALUES (?, ?)", [(1, "a"), (2,)])

def find(conn: sqlite3.Connection, user_id: int, name: str) -> None:
    conn.execute("SELECT id FROM users WHERE id = ?", (user_id,))
    conn.execute("SELECT id FROM users WHERE name = ?", name)
    # error: [param-type-mismatch] "parameters are a single int, which sqlite3 rejects"
    conn.execute("SELECT id FROM users WHERE id = ?", user_id)

# Named placeholders
# `:name`, `@name` and `$name` placeholders take a dict.
with sqlite3.connect("app.db") as conn:
    conn.execute("SELECT id FROM users WHERE id = :id", {"id": 1})
    conn.execute("SELECT id FROM users WHERE id = :id", {"id": b"1"})
    # error: [extra-param] "call passes extra parameter 'ident'"
    # error: [param-count-mismatch] "call is missing parameter 'id'"
    conn.execute("SELECT id FROM users WHERE id = :id", {"ident": 1})
    # error: [extra-param] "call passes extra parameter 'extra'"
    conn.execute("SELECT id FROM users WHERE id = :id", {"id": b"1", "extra": 2})
    conn.execute("SELECT id FROM users WHERE id = @id OR id = $other", {"id": 1, "other": 2})
    # error: [param-count-mismatch] "call is missing parameter 'other'"
    conn.execute("SELECT id FROM users WHERE id = @id OR id = $other", {"id": 1})
```

