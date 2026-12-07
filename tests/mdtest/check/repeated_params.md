# Parameters used more than once

A named parameter, or a numbered one such as `$1`, is one value wherever the query uses
it: it takes the type of the first use that gives one.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE person (id INTEGER PRIMARY KEY, first_name TEXT, age INTEGER, score NUMERIC, born DATE);
```

## Uses that agree

```sql
SELECT id FROM person WHERE (%(first_name)s::text IS NULL OR first_name = %(first_name)s) AND (age > %(age)s OR score > %(age)s)
-- params: first_name: str (TEXT)
-- params: age: int (INT)
```

```sql
SELECT id FROM person WHERE $1::text IS NULL OR first_name = $1
-- params: 1: str (TEXT)
```

### SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

```sql
SELECT id FROM person WHERE :name IS NULL OR first_name = :name
-- params: name: str (TEXT)
```

## Uses PostgreSQL cannot match

PostgreSQL gives a parameter the type of its first use, a cast included, and rejects a
later use of another type category: `operator does not exist: text = integer`.

```python
# error: [rejected-query] "PostgreSQL cannot match parameter `x` types INT and TEXT"
a = "--sql\nDELETE FROM person WHERE id = %(x)s OR first_name = %(x)s"
# error: [rejected-query] "PostgreSQL cannot match parameter 1 types TEXT and DATE"
b = "--sql\nDELETE FROM person WHERE first_name = $1 OR born = $1"
# error: [rejected-query] "PostgreSQL cannot match parameter `x` types TEXT and INT"
c = "--sql\nDELETE FROM person WHERE %(x)s::text IS NULL OR id = %(x)s"
```

Numbers match each other, a later cast converts its parameter, and an `UPDATE` stores a
value its `WHERE` typed by assignment, so these are accepted:

```python
# error:
a = "--sql\nDELETE FROM person WHERE id = %(x)s OR score = %(x)s"
b = "--sql\nDELETE FROM person WHERE %(x)s::int = 1 OR %(x)s::text = 'a'"
c = "--sql\nDELETE FROM person WHERE first_name = %(x)s OR %(x)s::int = 1"
d = "--sql\nUPDATE person SET first_name = %(x)s WHERE id = %(x)s"
```

Only comparisons are checked: an operator such as `||` or `+` takes the type the parameter
already has, and `time` casts to `interval` implicitly.

```python
# error:
a = "--sql\nDELETE FROM person WHERE id = %(x)s OR first_name || %(x)s = 'a'"
b = "--sql\nDELETE FROM person WHERE born = %(x)s OR %(x)s + 1 > born"
c = "--sql\nDELETE FROM person WHERE %(x)s = INTERVAL '1 hour' OR %(x)s = TIME '10:00'"
```

So is a query passed to a helper that takes `Annotated[LiteralString, SQL]`:

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], /, **params: object) -> None: ...

# error: [rejected-query] "PostgreSQL cannot match parameter `x` types INT and TEXT"
execute("DELETE FROM person WHERE id = %(x)s OR first_name = %(x)s", x=1)
```

And a named query of a `.sql` file:

```toml
[tool.sqlty]
schema = "schema.sql"
queries = ["queries.sql"]
```

```sql
-- name: forget
-- error: [rejected-query] "PostgreSQL cannot match parameter `x` types INT and TEXT"
DELETE FROM person WHERE id = :x OR first_name = :x;
```

### SQLite compares any values

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

```python
# error:
a = "--sql\nDELETE FROM person WHERE id = :x OR first_name = :x"
```
