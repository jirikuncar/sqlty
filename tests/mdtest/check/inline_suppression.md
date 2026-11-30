# Inline suppression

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

## A comment ignores the diagnostics on its line

`# sqlty: ignore[rule]` drops one rule, several rules go in one comment, and a
bare `# sqlty: ignore` drops every diagnostic. In a multi-line call the comment
applies to the reported line.

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: str

class Closed(TypedDict, closed=True):
    id: str
    email: str

# error:
a = SQL[User]("--sql\nSELECT id FROM users")  # sqlty: ignore[column-type-mismatch]
b = SQL[User]("--sql\nSELECT id, name FROM users")  # sqlty: ignore
c = SQL[Closed]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")  # sqlty: ignore[column-type-mismatch, typeddict-key-mismatch]
d = SQL[User](  # sqlty: ignore[column-type-mismatch]
    "--sql\nSELECT id::INTEGER FROM users"
)
```

## What an ignore does not cover

A comment naming a rule that does not fire on its line leaves the type mismatch.
An ignore covers only its own line, and a hash inside a string is not a comment.

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: str

# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
# error: [unused-ignore] "'# sqlty: ignore[column-name-mismatch]' suppresses no diagnostic"
a = SQL[User]("--sql\nSELECT id::INTEGER FROM users")  # sqlty: ignore[column-name-mismatch]

# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
b = SQL[User]("--sql\nSELECT id::INTEGER FROM users")
r = SQL[User]("--sql\nSELECT id::INTEGER FROM users")  # sqlty: ignore[column-type-mismatch]

# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
c = SQL[User]("--sql\nSELECT id::INTEGER FROM users WHERE name = '# sqlty: ignore'")
```

## Fix keeps the comment

`check --fix` rewrites the query and leaves the suppression in place.

```python
from sqlty import SQL

q = SQL[tuple[int]]("--sql SELECT id::INTEGER FROM users")  # sqlty: ignore[inline-sql-comment]
# fixed: from sqlty import SQL
# fixed:
# fixed: q = SQL[tuple[int]]("--sql SELECT id::INTEGER FROM users")  # sqlty: ignore[inline-sql-comment]
```
