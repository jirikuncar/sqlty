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

## Uses PostgreSQL deduces after a stored value

A parameter stored as it is in an `INSERT` or a `SET` keeps no type until PostgreSQL
stores it, after typing its other uses but those of `FROM`, `JOIN` and an `UPDATE`'s
`WHERE`, and the stored column must then have the type those uses deduced. An argument of
`coalesce` with only string literals beside it is `text`: `inconsistent types deduced for
parameter $1`.

```python
# error: [rejected-query] "PostgreSQL cannot match parameter 1 types INT and TEXT"
a = "--sql\nINSERT INTO person (id, first_name) VALUES ($1, coalesce($1, ''))"
# error: [rejected-query] "PostgreSQL cannot match parameter 1 types INT and TEXT"
b = "--sql\nINSERT INTO person (id) SELECT $1 WHERE coalesce($1, '') = ''"
# error: [rejected-query] "PostgreSQL cannot match parameter 1 types INT and TEXT"
c = "--sql\nUPDATE person SET age = $1, first_name = coalesce($1, '') WHERE true"
# error: [rejected-query] "PostgreSQL cannot match parameter 1 types TEXT and INT"
d = "--sql\nINSERT INTO person (id, first_name) SELECT 1, $1 FROM person WHERE id = $1"
# error: [rejected-query] "PostgreSQL cannot match parameter 1 types INT and TEXT"
e = "--sql\nINSERT INTO person (id, first_name) VALUES ($1, upper($1))"
```

A function argument of the stored type's category, a string literal after another use has
typed the parameter, and a `WHERE` or `JOIN` that types the parameter before PostgreSQL
stores it are accepted:

```python
# error:
a = "--sql\nINSERT INTO person (id, first_name) VALUES ($1, coalesce($1, 0)::text)"
b = "--sql\nDELETE FROM person WHERE id = $1 OR coalesce($1, 0) = 0"
c = "--sql\nINSERT INTO person (id) SELECT $1 FROM person WHERE age = $1 AND $1 = '5'"
d = "--sql\nUPDATE person SET first_name = $1 WHERE id = $1"
e = "--sql\nINSERT INTO person (id, first_name) SELECT 1, $1 FROM person AS p JOIN person AS q ON q.id = p.age AND q.age = $1"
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
