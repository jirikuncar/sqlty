# ORDER BY and GROUP BY keys

`ORDER BY` and `GROUP BY` may name a select item by its alias or position. Completion
offers those first, with the item as detail and its type, then the columns in scope.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, total NUMERIC);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

## Alias and positions

```python
q = "--sql\nSELECT user_id, SUM(total) AS spent FROM orders GROUP BY 1 ORDER BY <CURSOR>"
# completions: spent column SUM(total) AS spent
# completions: 1 column user_id
# completions: 2 column SUM(total) AS spent
# completions: id column orders
# completions: total column orders
# completions: user_id column orders
```

## GROUP BY

```python
q = "--sql\nSELECT user_id, count(*) AS n FROM orders GROUP BY <CURSOR>"
# completions: n column count(*) AS n
# completions: 1 column user_id
# completions: 2 column count(*) AS n
# completions: id column orders
# completions: total column orders
# completions: user_id column orders
```

## Typed prefix

```python
q = "--sql\nSELECT user_id, SUM(total) AS spent FROM orders ORDER BY sp<CURSOR>"
# completions: spent column SUM(total) AS spent
# completions: split_part function split_part(string: text, delimiter: text, n: integer) -> text
```

```python
q = "--sql\nSELECT user_id, SUM(total) AS spent FROM orders ORDER BY 2<CURSOR>"
# completions: 2 column SUM(total) AS spent
```

## After another key

```python
q = "--sql\nSELECT id, name AS who FROM users ORDER BY 1, <CURSOR>"
# completions: who column name AS who
# completions: 1 column id
# completions: 2 column name AS who
# completions: id column users
# completions: name column users
```

## Set operation

`ORDER BY` of a set operation names the result columns of its first branch.

```python
q = "--sql\nSELECT id, name FROM users UNION SELECT id, user_id::text FROM orders ORDER BY <CURSOR>"
# completions: id column id
# completions: name column name
# completions: 1 column id
# completions: 2 column name
```

## Star

Under a `*`, the positions are those of the columns it expands to.

```python
q = "--sql\nSELECT * FROM users ORDER BY <CURSOR>"
# completions: 1 column id
# completions: 2 column name
# completions: id column users
# completions: name column users
```

## Subquery

```python
q = "--sql\nSELECT * FROM (SELECT name AS who FROM users ORDER BY <CURSOR>) t"
# completions: who column name AS who
# completions: 1 column name AS who
# completions: id column users
# completions: name column users
```

## Outside ORDER BY

```python
q = "--sql\nSELECT name AS who FROM users WHERE <CURSOR>"
# completions: id column users
# completions: name column users
```
