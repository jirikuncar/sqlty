# Keyword completion

After the names, completion offers the keywords and clause skeletons that fit the cursor.
A skeleton's detail is the snippet it inserts, in LSP syntax: `${1:name}` is a tab stop.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

## Empty query

```python
q = "--sql\n<CURSOR>"
# completions: SELECT … FROM … keyword SELECT ${1} FROM ${2}
# completions: WITH … AS (…) keyword WITH ${1:name} AS (
# completions:     ${2}
# completions: )
# completions: INSERT INTO … VALUES (…) keyword INSERT INTO ${1:table} (${2}) VALUES (${3})
# completions: UPDATE … SET … keyword UPDATE ${1:table} SET ${2}
# completions: DELETE FROM … WHERE … keyword DELETE FROM ${1:table} WHERE ${2}
```

## Typed prefix

```python
q = "--sql\nup<CURSOR>"
# completions: UPDATE … SET … keyword UPDATE ${1:table} SET ${2}
```

## After a statement

```python
q = "--sql\nSELECT 1; <CURSOR>"
# completions: SELECT … FROM … keyword SELECT ${1} FROM ${2}
# completions: WITH … AS (…) keyword WITH ${1:name} AS (
# completions:     ${2}
# completions: )
# completions: INSERT INTO … VALUES (…) keyword INSERT INTO ${1:table} (${2}) VALUES (${3})
# completions: UPDATE … SET … keyword UPDATE ${1:table} SET ${2}
# completions: DELETE FROM … WHERE … keyword DELETE FROM ${1:table} WHERE ${2}
```

## Subquery

```python
q = "--sql\nSELECT id FROM users WHERE id IN (<CURSOR>"
# completions: id column users
# completions: name column users
# completions: SELECT … FROM … keyword SELECT ${1} FROM ${2}
```

## Set operator

```python
q = "--sql\nSELECT id FROM users UNION <CURSOR>"
# completions: ALL keyword -
# completions: DISTINCT keyword -
# completions: SELECT … FROM … keyword SELECT ${1} FROM ${2}
```

```python
q = "--sql\nSELECT id FROM users UNION ALL <CURSOR>"
# completions: SELECT … FROM … keyword SELECT ${1} FROM ${2}
```

## After WHERE

```python
q = "--sql\nSELECT id FROM users WHERE id = 1 <CURSOR>"
# completions: GROUP BY keyword -
# completions: HAVING keyword -
# completions: ORDER BY keyword -
# completions: LIMIT keyword -
# completions: UNION keyword -
# completions: EXCEPT keyword -
# completions: INTERSECT keyword -
```

## After ORDER BY

```python
q = "--sql\nSELECT id FROM users ORDER BY id <CURSOR>"
# completions: ASC keyword -
# completions: DESC keyword -
# completions: LIMIT keyword -
```

```python
q = "--sql\nSELECT id FROM users ORDER BY id DESC <CURSOR>"
# completions: LIMIT keyword -
```

## After a JOIN

```python
q = "--sql\nSELECT * FROM users u JOIN users v <CURSOR>"
# completions: ON keyword -
# completions: USING keyword -
# completions: WHERE keyword -
# completions: JOIN keyword -
# completions: LEFT JOIN keyword -
# completions: INNER JOIN keyword -
# completions: CROSS JOIN keyword -
# completions: GROUP BY keyword -
# completions: HAVING keyword -
# completions: ORDER BY keyword -
# completions: ...
```

## Statements

```python
q = "--sql\nUPDATE users <CURSOR>"
# completions: SET keyword -
```

```python
q = "--sql\nUPDATE users SET name = 'a' <CURSOR>"
# completions: WHERE keyword -
# completions: RETURNING keyword -
# completions: FROM keyword -
```

```python
q = "--sql\nDELETE FROM users <CURSOR>"
# completions: WHERE keyword -
# completions: RETURNING keyword -
```

```python
q = "--sql\nINSERT INTO users (id) VALUES (1) <CURSOR>"
# completions: RETURNING keyword -
# completions: ON CONFLICT keyword -
```

```python
q = "--sql\nUPDATE users SET name = 'a' FROM orders <CURSOR>"
# completions: JOIN keyword -
# completions: WHERE keyword -
# completions: RETURNING keyword -
```

```python
q = "--sql\nINSERT INTO users SELECT id FROM users WHERE id > 1 <CURSOR>"
# completions: GROUP BY keyword -
# completions: HAVING keyword -
# completions: ORDER BY keyword -
# completions: LIMIT keyword -
# completions: UNION keyword -
# completions: EXCEPT keyword -
# completions: INTERSECT keyword -
```

```python
q = "--sql\nWITH t AS (SELECT 1) <CURSOR>"
# completions: SELECT … FROM … keyword SELECT ${1} FROM ${2}
# completions: INSERT INTO … VALUES (…) keyword INSERT INTO ${1:table} (${2}) VALUES (${3})
# completions: UPDATE … SET … keyword UPDATE ${1:table} SET ${2}
# completions: DELETE FROM … WHERE … keyword DELETE FROM ${1:table} WHERE ${2}
```

## After a string or placeholder

```python
q = "--sql\nSELECT id FROM users WHERE name = 'x' <CURSOR>"
# completions: GROUP BY keyword -
# completions: HAVING keyword -
# completions: ORDER BY keyword -
# completions: LIMIT keyword -
# completions: UNION keyword -
# completions: EXCEPT keyword -
# completions: INTERSECT keyword -
```

```python
q = "--sql\nSELECT id FROM users WHERE id = $1 <CURSOR>"
# completions: GROUP BY keyword -
# completions: HAVING keyword -
# completions: ORDER BY keyword -
# completions: LIMIT keyword -
# completions: UNION keyword -
# completions: EXCEPT keyword -
# completions: INTERSECT keyword -
```

## Half a clause

```python
q = "--sql\nSELECT id FROM users GROUP <CURSOR>"
# completions: BY keyword -
```

```python
q = "--sql\nSELECT id FROM users LEFT <CURSOR>"
# completions: JOIN keyword -
```

## Inside a function call

```python
q = "--sql\nSELECT EXTRACT(YEAR FROM id <CURSOR>"
# completions: None
```

```python
q = "--sql\nSELECT count(*) OVER (ORDER BY id <CURSOR>"
# completions: None
```

## After THEN or EXISTS

```python
q = "--sql\nSELECT CASE WHEN id = 1 THEN <CURSOR>"
# completions: None
```

```python
q = "--sql\nSELECT * FROM users WHERE EXISTS <CURSOR>"
# completions: None
```

## Inside an expression

```python
q = "--sql\nSELECT id FROM users WHERE <CURSOR>"
# completions: id column users
# completions: name column users
```

## Comment

```python
q = "--sql\nSELECT id FROM users -- <CURSOR>"
# completions: None
```

## String

```python
q = "--sql\nSELECT id FROM users WHERE name = 'a <CURSOR>"
# completions: None
```

## MySQL

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "mysql"
```

### After SELECT

```python
q = "--sql\nSELECT <CURSOR> FROM users"
# completions: id column users
# completions: name column users
# completions: DISTINCT keyword -
```

### After VALUES

```python
q = "--sql\nINSERT INTO users (id) VALUES (1) <CURSOR>"
# completions: ON DUPLICATE KEY UPDATE keyword -
```

### After a placeholder

```python
q = "--sql\nSELECT id FROM users WHERE id = ? <CURSOR>"
# completions: GROUP BY keyword -
# completions: HAVING keyword -
# completions: ORDER BY keyword -
# completions: LIMIT keyword -
# completions: UNION keyword -
# completions: EXCEPT keyword -
# completions: INTERSECT keyword -
```

### After WHERE in DELETE

```python
q = "--sql\nDELETE FROM users WHERE id = 1 <CURSOR>"
# completions: None
```

## DuckDB

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "duckdb"
```

### After WHERE

```python
q = "--sql\nSELECT id FROM users WHERE id = 1 <CURSOR>"
# completions: GROUP BY keyword -
# completions: HAVING keyword -
# completions: QUALIFY keyword -
# completions: ORDER BY keyword -
# completions: LIMIT keyword -
# completions: UNION keyword -
# completions: EXCEPT keyword -
# completions: INTERSECT keyword -
```
