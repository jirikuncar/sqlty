# Corpus: query parameters

A parameter takes the type of the column, operand or function argument it meets, and is nullable
when it is assigned to a nullable column. The placeholder spelling is the driver's: MySQL drivers take
`%s` and `%(name)s`, the protocol itself `?`, and SQLAlchemy's `text()` and sqlc's query files `:name`;
sqlite3 takes `?`, `?NNN` and `:name`. The type of a placeholder is the same whatever its spelling, so
the dialect sections differ in the SQL type names of the schema and in what the dialect reads as a
condition. PostgreSQL's parameters are in [postgres/params.md](../postgres/params.md).

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name VARCHAR(50) NOT NULL, age INT);
```

### Parameter styles

```sql
SELECT id FROM users WHERE name = %s AND age > %(min)s
-- params: 1: str (VARCHAR(50))
-- params: min: int (INT)

-- Question marks
INSERT INTO users (id, name, age) VALUES (?, ?, ?)
-- params: 1: int (INT) NOT NULL
-- params: 2: str (VARCHAR(50)) NOT NULL
-- params: 3: int (INT) NULL

-- INSERT ... SET
INSERT INTO users SET id = %s, name = %s, age = %s
-- params: 1: int (INT) NOT NULL
-- params: 2: str (VARCHAR(50)) NOT NULL
-- params: 3: int (INT) NULL

-- SQLAlchemy's `text()`, and sqlc's `sqlc.arg(name)` and `@name` in query files
SELECT id FROM users WHERE name = :name AND age > :min
-- params: name: str (VARCHAR(50))
-- params: min: int (INT)

-- A backslash escape in a string keeps the `?` inside it text.
SELECT 'it\'s ?', id FROM users WHERE name = ?
-- params: 1: str (VARCHAR(50))
```

### A parameter that has no column to take its type from

```sql
SELECT id FROM users WHERE nope = %s
-- params: 1: None (None)

SELECT id FROM users WHERE ? = ?
-- params: 1: None (None)
-- params: 2: None (None)
```

## SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    age INTEGER
);
```

### Placeholders by kind

```sql
SELECT id FROM users WHERE name = ? AND age > ?
-- params: 1: str (TEXT)
-- params: 2: int (INT)

-- SQLite reads any value as a condition, so `WHERE ?` takes any type.
SELECT id FROM users WHERE ? AND age > 1
-- params: 1: None (None)

-- Numbered question marks name the parameter.
SELECT id FROM users WHERE age > ?2 AND name = ?1
-- params: 1: str (TEXT)
-- params: 2: int (INT)

-- Named parameters
SELECT id FROM users WHERE name = :name OR name = :name || 'x' OR age = :age
-- params: name: str (TEXT)
-- params: age: int (INT)

-- A cast is not a named parameter.
SELECT CAST(:n AS INTEGER) FROM users WHERE id = :id AND age::TEXT = 'x'
-- params: n: int (INT)
-- params: id: int (INT)

INSERT INTO users (id, name, age) VALUES (?, ?, ?)
-- params: 1: int (INT) NOT NULL
-- params: 2: str (TEXT) NOT NULL
-- params: 3: int (INT) NULL

-- A row assignment takes one parameter per column.
UPDATE users SET (name, age) = (?, ?) WHERE id = ?
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL
-- params: 3: int (INT)

UPDATE users SET (name, age) = (SELECT ?, ?) WHERE id = ?
-- params: 1: str (TEXT) NOT NULL
-- params: 2: int (INT) NULL
-- params: 3: int (INT)

-- Placeholders in literals and comments are text
SELECT '?' AS q, ':x' AS c FROM users WHERE id = ? -- ? :y
-- params: 1: int (INT)

-- IS
SELECT id FROM users WHERE age IS ? AND name IS NOT :name
-- params: 1: int (INT)
-- params: name: str (TEXT)
```
