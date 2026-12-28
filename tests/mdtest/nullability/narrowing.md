# Nullability: narrowing by conditions (PostgreSQL)

A row that survives a condition NULL cannot satisfy has a non-null column there.
`WHERE`, `HAVING` and the `ON` of inner joins narrow the columns they
test.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    nick TEXT,
    age INTEGER,
    prefs JSONB NOT NULL
);
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL,
    total NUMERIC(10, 2),
    note TEXT
);
```

## Conditions narrow a column

```sql
-- IS NOT NULL
SELECT nick, age FROM users WHERE nick IS NOT NULL
-- inferred: tuple[str, int | None]

-- `SELECT *` is narrowed too.
SELECT * FROM users WHERE age IS NOT NULL
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: nick: str | None (TEXT)
-- columns: age: int (INT)
-- columns: prefs: typing.Any (JSONB)
```

NULL is never equal, less or greater than anything, nor `IN` a list, `BETWEEN` bounds or
`LIKE` a pattern, so a row that passes has the column.

```sql
SELECT age FROM users WHERE age = 18
-- inferred: tuple[int]

SELECT age, nick FROM users WHERE age > 18 AND nick LIKE 'a%'
-- inferred: tuple[int, str]

SELECT age FROM users WHERE age IN (18, 21)
-- inferred: tuple[int]

SELECT age FROM users WHERE age BETWEEN 18 AND 65
-- inferred: tuple[int]

-- Through a strict function or arithmetic: `lower(nick)` is NULL only for a NULL `nick`.
SELECT nick FROM users WHERE lower(nick) = 'x'
-- inferred: tuple[str]

SELECT age FROM users WHERE age + 1 > 19
-- inferred: tuple[int]

SELECT lower(nick) FROM users WHERE lower(nick) IS NOT NULL
-- inferred: tuple[str]
```

The rule of the call decides: `upper` of a range is NULL for an infinite bound too, so
`upper(int4range(age, 100))` proves nothing about `age`.

```sql
SELECT age FROM users WHERE upper(int4range(age, 100)) IS NOT NULL
-- inferred: tuple[int | None]

-- A NULL bound makes a range unbounded, never NULL.
SELECT age FROM users WHERE int4range(age, 100) IS NOT NULL
-- inferred: tuple[int | None]
```

`OR` proves only what both sides prove.

```sql
SELECT age, nick FROM users WHERE age > 18 OR nick = 'x'
-- inferred: tuple[int | None, str | None]

SELECT age FROM users WHERE age > 18 OR age < 10
-- inferred: tuple[int]

-- `IS NULL` makes the column `None`; `COALESCE(...)` tells nothing about it.
SELECT age, nick FROM users WHERE age IS NULL AND coalesce(nick, 'x') = 'x'
-- inferred: tuple[None, str | None]

-- Only a test every row passes proves the column NULL.
SELECT age FROM users WHERE age IS NULL OR age > 1
-- inferred: tuple[int | None]

SELECT age FROM users WHERE NOT (age IS NOT NULL)
-- inferred: tuple[None]

SELECT u.age FROM (SELECT age FROM users WHERE age IS NULL) AS u
-- inferred: tuple[int | None]

SELECT nick FROM users WHERE nick IS DISTINCT FROM 'x'
-- inferred: tuple[str | None]

-- `NOT` flips what is proven: a false comparison is not NULL either.
SELECT age, nick FROM users WHERE NOT (age > 18) AND nick IS NOT NULL
-- inferred: tuple[int, str]
```

A column is narrowed only by what every side of an `OR` proves, but an expression is
not NULL when it is not NULL under each side apart.

```sql
SELECT COALESCE(age, length(nick)), age + length(nick) FROM users WHERE age IS NOT NULL OR nick IS NOT NULL
-- inferred: tuple[int, int | None]

SELECT COALESCE(age, length(nick)) FROM users WHERE NOT (age IS NULL AND nick IS NULL)
-- inferred: tuple[int]

-- The cases of an `AND` of `OR`s are each pair of their sides.
SELECT
    COALESCE(age, length(nick)),
    CASE WHEN age IS NULL THEN length(nick) ELSE age END
FROM users
WHERE (age IS NOT NULL AND id > 1) OR (age IS NULL AND nick IS NOT NULL)
-- inferred: tuple[int, int]

-- Past 32 cases, they merge into what all of them prove, as for a column.
SELECT COALESCE(age, length(nick)) FROM users
WHERE (age IS NOT NULL OR nick IS NOT NULL)
    AND (id = 1 OR id = 2) AND (id = 3 OR id = 4) AND (id = 5 OR id = 6)
    AND (id = 7 OR id = 8) AND (id = 9 OR id = 10)
-- inferred: tuple[int | None]

-- A side that contradicts itself holds for no row and proves everything.
SELECT age, nick FROM users WHERE (age IS NULL AND age > 18) OR nick IS NOT NULL
-- inferred: tuple[int | None, str]

-- A `CASE` branch no row reaches does not make it nullable.
SELECT CASE WHEN age IS NULL THEN NULL ELSE age END FROM users WHERE age IS NOT NULL
-- inferred: tuple[int]
```

`x IS DISTINCT FROM NULL` is `x IS NOT NULL`, and `x IS NOT DISTINCT FROM NULL` is
`x IS NULL`.

```sql
SELECT nick, age FROM users WHERE nick IS DISTINCT FROM NULL AND NOT (age IS NOT DISTINCT FROM NULL)
-- inferred: tuple[str, int]
```

A correlated `EXISTS` holds when some row passes its `WHERE`, so what that `WHERE`
proves about the outer query holds too. `NOT EXISTS`, and an aggregate that returns a
row when none matches, prove nothing.

```sql
SELECT u.nick FROM users u WHERE EXISTS (SELECT 1 FROM orders o WHERE o.note = u.nick)
-- inferred: tuple[str]

SELECT u.nick FROM users u WHERE NOT EXISTS (SELECT 1 FROM orders o WHERE o.note = u.nick)
-- inferred: tuple[str | None]

SELECT u.nick FROM users u WHERE EXISTS (SELECT count(*) FROM orders o WHERE o.note = u.nick)
-- inferred: tuple[str | None]

-- HAVING
SELECT age, max(total) FROM users JOIN orders ON orders.user_id = users.id GROUP BY age HAVING age IS NOT NULL AND max(total) IS NOT NULL
-- inferred: tuple[int, decimal.Decimal]
```

`doc ? 'key'` is also true for an array that holds the string `'key'`, and `doc -> 'key'` is
NULL there, so the accessor stays optional. The column itself is narrowed.

`typing.Any` already admits `None`, so a column check uses a cast to see it:

```sql
SELECT (prefs -> 'theme')::TEXT, (prefs ->> 'theme')::TEXT, (prefs -> 'lang')::TEXT FROM users WHERE prefs ? 'theme'
-- inferred: tuple[str | None, str | None, str | None]

-- Testing the accessor itself narrows it:
SELECT (prefs -> 'theme')::TEXT FROM users WHERE (prefs -> 'theme') IS NOT NULL
-- inferred: tuple[str]
```

## A column proven NULL is None

`IS NULL` in `WHERE` makes the column `None` in the result, except under a `*` and in a
set operation with a branch sqlty cannot type. A composite value keeps its type too: its
`IS NULL` holds when every field is NULL, a value PostgreSQL still returns.

```toml
[tool.sqlty]
schema = "types.sql"
```

`types.sql`:

```sql
CREATE TYPE address AS (street TEXT, zip INT);
CREATE TABLE people (id INTEGER PRIMARY KEY, nick TEXT, home address, born DATE);
CREATE TABLE misc (x TEXT);
```

```sql
SELECT nick FROM people WHERE nick IS NULL
-- inferred: tuple[None]

SELECT home FROM people WHERE home IS NULL
-- columns: home: tuple[str | None, int | None] | None (ADDRESS)

SELECT * FROM people WHERE nick IS NULL
-- columns: id: int (INT)
-- columns: nick: str | None (TEXT)
-- columns: home: tuple[str | None, int | None] | None (ADDRESS)
-- columns: born: datetime.date | None (DATE)

SELECT nick FROM people WHERE nick IS NULL UNION ALL TABLE misc
-- inferred: tuple[str | None]
```

## AND, OR and CASE read their right side under the left

```sql
SELECT age IS NOT NULL AND age > 18, age > 18 AND age IS NOT NULL, age IS NULL OR age > 18 FROM users
-- inferred: tuple[bool, bool | None, bool]

-- Each operand of a chain reads the ones before it.
SELECT
    age IS NOT NULL AND nick IS NOT NULL AND age > length(nick),
    age IS NULL OR nick IS NULL OR age > length(nick),
    (age IS NOT NULL AND nick IS NULL OR age IS NOT NULL AND id > 1) AND id > 0 AND age <> 5
FROM users
-- inferred: tuple[bool, bool, bool]

SELECT
    CASE WHEN age IS NOT NULL THEN age ELSE 0 END,
    CASE WHEN age IS NULL THEN 0 ELSE age END,
    CASE WHEN age > 18 THEN age END,
    CASE WHEN age IS NULL THEN age ELSE 0 END
FROM users
-- inferred: tuple[int, int, int | None, int | None]

-- A simple `CASE` tests equality with its operand.
SELECT CASE age WHEN 18 THEN age ELSE 0 END, CASE nick WHEN 'x' THEN nick END FROM users
-- inferred: tuple[int, str | None]

-- Later branches see the earlier conditions fail.
SELECT CASE WHEN age IS NULL THEN 0 WHEN nick IS NULL THEN 1 ELSE age + length(nick) END FROM users
-- inferred: tuple[int]
```

## A CASE branch narrows the JSON it builds

A JSON object built only when the joined row exists has its `NOT NULL` columns non-null;
`ELSE NULL` makes the column nullable, not its keys.

```sql
SELECT CASE WHEN orders.id IS NOT NULL THEN json_build_object('id', orders.id, 'user_id', orders.user_id, 'total', orders.total) ELSE NULL END AS doc
FROM users LEFT JOIN orders ON orders.user_id = users.id
-- json: doc: {id: integer, user_id: integer, total: number | null}
```

A guard on a nullable column of the joined row narrows that column and proves the row
present.

```sql
SELECT CASE WHEN orders.total IS NOT NULL THEN json_build_object('id', orders.id, 'total', orders.total, 'note', orders.note) END AS doc
FROM users LEFT JOIN orders ON orders.user_id = users.id
-- json: doc: {id: integer, total: number, note: string | null}

-- A guard on another relation does not narrow the joined row.
SELECT CASE WHEN users.age IS NOT NULL THEN json_build_object('id', orders.id, 'user_id', orders.user_id) END AS doc
FROM users LEFT JOIN orders ON orders.user_id = users.id
-- json: doc: {id: integer | null, user_id: integer | null}

-- Later branches see the earlier conditions fail.
SELECT CASE WHEN orders.id IS NULL THEN NULL ELSE json_build_object('id', orders.id) END AS doc
FROM users LEFT JOIN orders ON orders.user_id = users.id
-- json: doc: {id: integer}
```

```python
from typing import Annotated, LiteralString, TypedDict
from sqlty import SQL

def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> T: ...

class Order(TypedDict):
    id: int
    user_id: int

class Row(TypedDict):
    doc: Order | None

row = fetch_one("SELECT CASE WHEN orders.id IS NOT NULL THEN json_build_object('id', orders.id, 'user_id', orders.user_id) ELSE NULL END AS doc FROM users LEFT JOIN orders ON orders.user_id = users.id", Row)
# error:
```

### A guard on the whole row or on the foreign key

`w IS NULL` is true for the row of NULLs an outer join adds, so where it is not, the
joined row is there. A nullable foreign key the join matches exactly finds its row
where the key is not NULL.

`schema.sql`:

```sql
CREATE TABLE owners (id INTEGER PRIMARY KEY, name TEXT NOT NULL, region TEXT, code TEXT, UNIQUE (region, code));
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    owner_id INTEGER REFERENCES owners (id),
    region TEXT,
    code TEXT,
    FOREIGN KEY (region, code) REFERENCES owners (region, code)
);
```

```sql
SELECT
    CASE WHEN w IS NULL THEN NULL ELSE jsonb_build_object('id', w.id, 'name', w.name) END AS a,
    CASE WHEN o.owner_id IS NULL THEN NULL ELSE jsonb_build_object('id', w.id, 'name', w.name) END AS b
FROM orders o LEFT JOIN owners w ON w.id = o.owner_id
-- json: a: {id: integer, name: string}
-- json: b: {id: integer, name: string}

SELECT w.name FROM orders o LEFT JOIN owners w ON w.region = o.region AND w.code = o.code
WHERE o.region IS NOT NULL AND o.code IS NOT NULL
-- inferred: tuple[str]

-- Part of the key, or a join on columns that are no foreign key, can find no row.
SELECT w.name FROM orders o LEFT JOIN owners w ON w.region = o.region AND w.code = o.code
WHERE o.region IS NOT NULL
-- inferred: tuple[str | None]

SELECT w.name FROM orders o LEFT JOIN owners w ON w.id = o.id WHERE o.owner_id IS NOT NULL
-- inferred: tuple[str | None]

-- A subquery's own `o` says nothing of the outer one's key.
SELECT (SELECT jsonb_build_object('name', w.name) FROM orders o WHERE o.owner_id IS NOT NULL LIMIT 1) AS a
FROM orders o LEFT JOIN owners w ON w.id = o.owner_id
-- json: a: {name: string | null}
```

## Narrowing stays in its query

A derived table or CTE is narrowed by its own conditions, not by the outer query.

```sql
SELECT age FROM (SELECT age FROM users WHERE age IS NOT NULL) d
-- inferred: tuple[int]

SELECT d.age FROM (SELECT age FROM users) d WHERE d.age IS NOT NULL
-- inferred: tuple[int]

-- A subquery reads the facts of the query around it:
SELECT (SELECT users.age) FROM users WHERE users.age IS NOT NULL
-- inferred: tuple[int]

SELECT (SELECT users.age) FROM users
-- inferred: tuple[int | None]
```
