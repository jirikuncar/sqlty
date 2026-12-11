# Nullability: set operations (PostgreSQL)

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
    age INTEGER
);
CREATE TABLE admins (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    nick TEXT,
    age INTEGER NOT NULL
);
```

## Set operations

```sql
-- UNION is nullable if either side is
SELECT id, name, nick, age FROM users UNION SELECT id, name, nick, age FROM admins
-- inferred: tuple[int, str, str | None, int | None]

SELECT age FROM admins UNION ALL SELECT age FROM admins
-- inferred: tuple[int]

SELECT age FROM admins UNION ALL SELECT age FROM users UNION ALL SELECT age FROM admins
-- inferred: tuple[int | None]

-- A literal `NULL` branch makes the column optional.
SELECT age FROM admins UNION ALL SELECT NULL::INTEGER
-- inferred: tuple[int | None]

-- INTERSECT is nullable only if both sides are
SELECT age FROM users INTERSECT SELECT age FROM admins
-- inferred: tuple[int]

SELECT age FROM users INTERSECT SELECT age FROM users
-- inferred: tuple[int | None]

-- EXCEPT follows its left side
SELECT age FROM admins EXCEPT SELECT age FROM users
-- inferred: tuple[int]

SELECT age FROM users EXCEPT SELECT age FROM admins
-- inferred: tuple[int | None]

-- A set operation in a derived table
SELECT d.age FROM (SELECT age FROM admins UNION SELECT age FROM users) d
-- inferred: tuple[int | None]
```
