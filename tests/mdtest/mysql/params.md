# MySQL query parameters

MySQL drivers take `%s` and `%(name)s`; the protocol itself takes `?`; SQLAlchemy's `text()`
and sqlc's query files take `:name`.

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name VARCHAR(50) NOT NULL, age INT);
```

## Parameter styles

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
