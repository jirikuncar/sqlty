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

## Outer joins: a non-null column proves the row is there

A `LEFT JOIN` makes the joined relation optional. A `WHERE` that NULL cannot satisfy on one
of its columns drops the null-extended rows, so the whole relation is back to its schema.

```sql
SELECT users.id, orders.id, orders.total FROM users LEFT JOIN orders ON orders.user_id = users.id
-- inferred: tuple[int, int | None, decimal.Decimal | None]

SELECT users.id, orders.id, orders.total FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE orders.id IS NOT NULL
-- inferred: tuple[int, int, decimal.Decimal | None]

SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE orders.total > 100
-- inferred: tuple[int, int]

-- `IS NULL` is the anti-join: the relation stays optional, and the column tested is `None`.
SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE orders.id IS NULL
-- inferred: tuple[int, None]

-- An `OR` keeps the join optional unless both sides prove the relation.
SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE users.id = 1 OR orders.id = 1
-- inferred: tuple[int, int | None]

SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id WHERE orders.id = 1 OR orders.total > 1
-- inferred: tuple[int, int]
```

`RIGHT` and `FULL` joins null-extend the other side, and a condition on the preserved
side proves nothing about it.

```sql
SELECT users.id, orders.id FROM users RIGHT JOIN orders ON orders.user_id = users.id WHERE users.id = 1
-- inferred: tuple[int, int]

SELECT users.id, orders.id FROM users FULL JOIN orders ON orders.user_id = users.id WHERE users.id = 1
-- inferred: tuple[int, int | None]
```

### The ON of a join and the rows it keeps

```sql
-- The ON of an outer join filters nothing
SELECT users.id, orders.id FROM users LEFT JOIN orders ON orders.user_id = users.id AND orders.total IS NOT NULL
-- inferred: tuple[int, int | None]

-- The ON of an inner join narrows earlier outer joins
SELECT users.id, orders.id, o2.id FROM users LEFT JOIN orders ON orders.user_id = users.id JOIN orders o2 ON o2.id = orders.id
-- inferred: tuple[int, int, int]

-- An inner join inside the group that a `LEFT JOIN` null-extends narrows only the group:
SELECT users.id, orders.id, o2.id FROM users LEFT JOIN (orders JOIN orders o2 ON o2.id = orders.id) ON orders.user_id = users.id
-- inferred: tuple[int, int | None, int | None]
```

## Outer joins to one row are never null-extended

An aggregate without `GROUP BY` returns exactly one row, so `LEFT JOIN ... ON TRUE` to it
always matches.

```sql
SELECT c.n, c.total FROM users
LEFT JOIN LATERAL (SELECT count(*) AS n, sum(orders.total) AS total FROM orders WHERE orders.user_id = users.id) c ON TRUE
-- inferred: tuple[int, decimal.Decimal | None]

SELECT c.n FROM users LEFT JOIN (SELECT count(*) AS n FROM orders) c ON TRUE
-- inferred: tuple[int]

SELECT jsonb_build_object('n', c.n) AS doc FROM users
LEFT JOIN LATERAL (SELECT count(*) AS n FROM orders WHERE orders.user_id = users.id) c ON TRUE
-- json: doc: {n: integer}

-- A condition other than `TRUE` can fail, and a grouped query can return no row.
SELECT c.n FROM users LEFT JOIN (SELECT count(*) AS n FROM orders) c ON c.n > 0
-- inferred: tuple[int | None]

SELECT c.n FROM users
LEFT JOIN LATERAL (SELECT count(*) AS n FROM orders WHERE orders.user_id = users.id GROUP BY orders.user_id) c ON TRUE
-- inferred: tuple[int | None]

SELECT c.n FROM users
LEFT JOIN LATERAL (SELECT count(*) AS n FROM orders HAVING count(*) > 1) c ON TRUE
-- inferred: tuple[int | None]
```

## Outer joins through a foreign key

A `NOT NULL` foreign key always references a row, so a `LEFT JOIN` from the
referencing table to the referenced one on exactly the key's columns always matches.
The referenced table's own nullable columns stay nullable.

`schema.sql`:

```sql
CREATE TABLE teams (id INTEGER PRIMARY KEY, name TEXT NOT NULL, motto TEXT, region TEXT, code TEXT, UNIQUE (region, code));
CREATE TABLE players (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL REFERENCES teams (id),
    coach_id INTEGER REFERENCES teams (id),
    region TEXT NOT NULL,
    code TEXT NOT NULL,
    FOREIGN KEY (region, code) REFERENCES teams (region, code)
);
CREATE TABLE fans (id INTEGER PRIMARY KEY, team_id INTEGER NOT NULL);
ALTER TABLE fans ADD CONSTRAINT fans_team FOREIGN KEY (team_id) REFERENCES teams;
```

```sql
SELECT t.name, t.motto FROM players p LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str, str | None]

SELECT t.name FROM players p LEFT JOIN teams t ON p.region = t.region AND p.code = t.code
-- inferred: tuple[str]

SELECT t.name FROM teams t RIGHT JOIN fans f ON f.team_id = t.id
-- inferred: tuple[str]
```

### An action with a column list

PostgreSQL 15's `ON DELETE SET NULL | DEFAULT (cols)` names the columns the action
sets. The foreign key is read in `CREATE TABLE` and in `ALTER TABLE ... ADD CONSTRAINT`,
the form `pg_dump` writes.

`schema.sql`:

```sql
CREATE TABLE teams (region TEXT, code TEXT, name TEXT NOT NULL, PRIMARY KEY (region, code));
CREATE TABLE players (
    id INTEGER PRIMARY KEY,
    region TEXT NOT NULL,
    code TEXT NOT NULL DEFAULT 'free',
    FOREIGN KEY (region, code) REFERENCES teams (region, code) ON DELETE SET DEFAULT (code)
);
CREATE TABLE fans (id INTEGER PRIMARY KEY, region TEXT NOT NULL, code TEXT NOT NULL DEFAULT 'free');
ALTER TABLE fans
    ADD CONSTRAINT fans_team
    FOREIGN KEY (region, code) REFERENCES teams (region, code) ON DELETE SET DEFAULT (code);
```

```sql
SELECT t.name FROM players p LEFT JOIN teams t ON t.region = p.region AND t.code = p.code
-- inferred: tuple[str]

SELECT t.name FROM fans f LEFT JOIN teams t ON t.region = f.region AND t.code = f.code
-- inferred: tuple[str]
```

### Joins that can miss and scalar subqueries

A nullable key column, a condition that is not exactly the key, a referenced relation
that is not the table itself, and a referencing row that is itself null-extended can
all leave the joined row NULL.

```sql
SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.coach_id
-- inferred: tuple[str | None]

SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.team_id AND t.motto IS NOT NULL
-- inferred: tuple[str | None]

SELECT t.name FROM players p LEFT JOIN teams t ON p.region = t.region
-- inferred: tuple[str | None]

SELECT t.name FROM players p LEFT JOIN (SELECT * FROM teams WHERE motto IS NOT NULL) t ON t.id = p.team_id
-- inferred: tuple[str | None]

WITH teams AS (SELECT * FROM teams WHERE motto IS NOT NULL)
SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str | None]

SELECT t.name FROM fans f LEFT JOIN players p ON p.id = f.id LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str | None]
```

A scalar subquery that reads one table by exactly the columns a `NOT NULL` foreign
key of the outer row references finds that row, so it is NULL only when the column
it selects can be.

```sql
SELECT
    (SELECT t.name FROM teams t WHERE t.id = p.team_id),
    (SELECT t.motto FROM teams t WHERE t.id = p.team_id),
    (SELECT name FROM teams WHERE p.region = teams.region AND p.code = teams.code)
FROM players p
-- inferred: tuple[str, str | None, str]

-- A nullable key, another condition and a null-extended outer row can find no row.
SELECT
    (SELECT t.name FROM teams t WHERE t.id = p.coach_id),
    (SELECT t.name FROM teams t WHERE t.id = p.team_id AND t.motto IS NOT NULL),
    (SELECT t.name FROM teams t WHERE t.region = p.region)
FROM players p
-- inferred: tuple[str | None, str | None, str | None]

SELECT (SELECT t.name FROM teams t WHERE t.id = p.team_id) FROM fans f LEFT JOIN players p ON p.id = f.id
-- inferred: tuple[str | None]
```

The same holds for a lookup of the outer row's own key in its table: it finds the outer
row itself. The key's columns must be equal to themselves, not NULL in the outer row.

```sql
SELECT
    (SELECT t2.name FROM teams t2 WHERE t2.id = t.id),
    (SELECT t2.motto FROM teams t2 WHERE t2.id = t.id),
    (SELECT t2.name FROM teams t2 WHERE t2.region = t.region AND t2.code = t.code)
FROM teams t
-- inferred: tuple[str, str | None, str | None]

SELECT
    (SELECT t2.name FROM teams t2 WHERE t2.region = t.region AND t2.code = t.code),
    (SELECT t2.name FROM teams t2 WHERE t2.region = t.region),
    (SELECT t2.name FROM teams t2 WHERE t2.id = t.id + 1)
FROM teams t
WHERE t.region IS NOT NULL AND t.code IS NOT NULL
-- inferred: tuple[str, str | None, str | None]
```

### A key that may not hold

A `DEFERRABLE` key is checked at commit, so a transaction can see a row that
references nothing yet. A key added `NOT VALID` is not checked on the rows already
there until `VALIDATE CONSTRAINT`. A query may not see a row of a table with row-level
security, whatever references it.

`schema.sql`:

```sql
CREATE TABLE teams (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE secrets (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
ALTER TABLE secrets ENABLE ROW LEVEL SECURITY;
CREATE TABLE players (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL REFERENCES teams (id) DEFERRABLE INITIALLY DEFERRED,
    secret_id INTEGER NOT NULL REFERENCES secrets (id),
    former_id INTEGER NOT NULL,
    next_id INTEGER NOT NULL
);
ALTER TABLE players ADD CONSTRAINT former FOREIGN KEY (former_id) REFERENCES teams (id) NOT VALID;
ALTER TABLE players ADD CONSTRAINT next FOREIGN KEY (next_id) REFERENCES teams (id) NOT VALID;
ALTER TABLE players VALIDATE CONSTRAINT next;
```

```sql
SELECT t.name, s.name, f.name, n.name FROM players p
LEFT JOIN teams t ON t.id = p.team_id
LEFT JOIN secrets s ON s.id = p.secret_id
LEFT JOIN teams f ON f.id = p.former_id
LEFT JOIN teams n ON n.id = p.next_id
-- inferred: tuple[str | None, str | None, str | None, str]

SELECT (SELECT t.name FROM teams t WHERE t.id = p.team_id) FROM players p
-- inferred: tuple[str | None]
```

### SQLite

SQLite checks foreign keys only after `PRAGMA foreign_keys = ON`.

```toml
[tool.sqlty]
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE teams (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE players (id INTEGER PRIMARY KEY, team_id INTEGER NOT NULL REFERENCES teams (id));
```

```sql
SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str | None]

SELECT (SELECT t.name FROM teams t WHERE t.id = p.team_id) FROM players p
-- inferred: tuple[str | None]
```

### MySQL

MySQL checks foreign keys in InnoDB tables, its default engine, and ignores them in
the others.

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE teams (id INT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE players (id INT PRIMARY KEY, team_id INT NOT NULL, FOREIGN KEY (team_id) REFERENCES teams (id));
CREATE TABLE fans (id INT PRIMARY KEY, team_id INT NOT NULL, FOREIGN KEY (team_id) REFERENCES teams (id)) ENGINE = MyISAM;
```

```sql
SELECT t.name FROM players p LEFT JOIN teams t ON t.id = p.team_id
-- inferred: tuple[str]

SELECT t.name FROM fans f LEFT JOIN teams t ON t.id = f.team_id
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
