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

`GROUP BY` offers the same, and after another key the list starts again.

```python
q = "--sql\nSELECT user_id, SUM(total) AS spent FROM orders GROUP BY 1 ORDER BY <CURSOR>"
# completions: spent result SUM(total) AS spent
# completions: 1 result user_id
# completions: 2 result SUM(total) AS spent
# completions: id column orders
# completions: total column orders
# completions: user_id column orders
```

```python
q = "--sql\nSELECT user_id, count(*) AS n FROM orders GROUP BY <CURSOR>"
# completions: n result count(*) AS n
# completions: 1 result user_id
# completions: 2 result count(*) AS n
# completions: id column orders
# completions: total column orders
# completions: user_id column orders
```

```python
q = "--sql\nSELECT id, name AS who FROM users ORDER BY 1, <CURSOR>"
# completions: who result name AS who
# completions: 1 result id
# completions: 2 result name AS who
# completions: id column users
# completions: name column users
```

## Typed prefix

A prefix filters the keys, and an implicit alias counts.

```python
q = "--sql\nSELECT user_id, SUM(total) AS spent FROM orders ORDER BY sp<CURSOR>"
# completions: spent result SUM(total) AS spent
# completions: split_part function split_part(string: text, delimiter: text, n: integer) -> text
```

```python
q = "--sql\nSELECT user_id, SUM(total) AS spent FROM orders ORDER BY 2<CURSOR>"
# completions: 2 result SUM(total) AS spent
```

```python
q = "--sql\nSELECT name who FROM users ORDER BY w<CURSOR>"
# completions: who result name who
# completions: websearch_to_tsquery function websearch_to_tsquery([config: regconfig, ] query: text) -> tsquery
# completions: width function width(box) -> double precision
# completions: width_bucket function width_bucket(operand: numeric, low: numeric, high: numeric, count: integer) -> integer (+2 more)
```

## Where the positions come from

`ORDER BY` of a set operation names the result columns of its first branch.

```python
q = "--sql\nSELECT id, name FROM users UNION SELECT id, user_id::text FROM orders ORDER BY <CURSOR>"
# completions: id result id
# completions: name result name
# completions: 1 result id
# completions: 2 result name
```

Under a `*`, the positions are those of the columns it expands to, also next to an alias.

```python
q = "--sql\nSELECT * FROM users ORDER BY <CURSOR>"
# completions: 1 result id
# completions: 2 result name
# completions: id column users
# completions: name column users
```

```python
q = "--sql\nSELECT *, name AS n FROM users ORDER BY <CURSOR>"
# completions: n result n
# completions: 1 result id
# completions: 2 result name
# completions: 3 result n
# completions: id column users
# completions: name column users
```

A subquery has its own keys.

```python
q = "--sql\nSELECT * FROM (SELECT name AS who FROM users ORDER BY <CURSOR>) t"
# completions: who result name AS who
# completions: 1 result name AS who
# completions: id column users
# completions: name column users
```

## Not a key

A name or position is a key only as a whole key, and only in `ORDER BY` and `GROUP BY`.

```python
q = "--sql\nSELECT user_id, SUM(total) AS spent FROM orders ORDER BY total + <CURSOR>"
# completions: id column orders
# completions: total column orders
# completions: user_id column orders
```

```python
q = "--sql\nSELECT id, name FROM users UNION SELECT id, email FROM users ORDER BY id + <CURSOR>"
# completions: id column users
# completions: name column users
```

```python
q = "--sql\nSELECT name AS who FROM users WHERE <CURSOR>"
# completions: id column users
# completions: name column users
```
