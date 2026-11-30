# Rewrite Contract

`rewrite` wraps a `--sql` string only when it is a query with a known row type, and edits nothing else in the file.

## Surrounding code

Other statements and queries are kept as they are.

```python
x = 1
q = "--sql\nSELECT 1::INTEGER"
y = 2
b = "--sql\nSELECT id::TEXT FROM t"
# rewritten-file: from sqlty import SQL
# rewritten-file: x = 1
# rewritten-file: q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
# rewritten-file: y = 2
# rewritten-file: b = SQL[tuple[str]]("--sql\nSELECT id::TEXT FROM t")
```

An already wrapped query is not wrapped twice.

```python
q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
# rewritten-file: q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
```

A raw or f-string is not a query.

```python
a = f"--sql\nSELECT {x}::INTEGER"
b = r"--sql\nSELECT 1::INTEGER"
# rewritten-file: a = f"--sql\nSELECT {x}::INTEGER"
# rewritten-file: b = r"--sql\nSELECT 1::INTEGER"
```

## Not a query with a row type

A query of only whitespace, or one without casts, has no row type.

```python
q = "--sql   "
# rewritten-file: q = "--sql   "
```

```python
q = "--sql\nSELECT id, name FROM users"
# rewritten-file: q = "--sql\nSELECT id, name FROM users"
```

Statements that return no rows stay unwrapped.

```python
q = "--sql\nDROP TABLE users"
# rewritten-file: q = "--sql\nDROP TABLE users"
```

```python
q = "--sql\nBEGIN"
# rewritten-file: q = "--sql\nBEGIN"
```

PostgreSQL's `SELECT ... INTO` creates a table from the rows and returns none.

```python
q = "--sql\nSELECT id::INTEGER INTO TEMP backup FROM users"
# rewritten-file: q = "--sql\nSELECT id::INTEGER INTO TEMP backup FROM users"
```

### MySQL `SELECT ... INTO @variable`

MySQL's `SELECT ... INTO @variable` stores the row in the variables and returns
none.

```toml
[tool.sqlty]
dialect = "mysql"
```

```python
q = "--sql\nSELECT id INTO @last_id FROM users ORDER BY id DESC LIMIT 1"
# rewritten-file: q = "--sql\nSELECT id INTO @last_id FROM users ORDER BY id DESC LIMIT 1"
```

## Sentinel

With `untyped = "sentinel"` a statement without rows, or the space form, is still left alone
(see `untyped.md` for the rest).

```toml
[tool.sqlty]
untyped = "sentinel"
```

```python
q = "--sql\nCOMMIT"
# rewritten-file: q = "--sql\nCOMMIT"
```

```python
q = "--sql SELECT FROM users"
# rewritten-file: q = "--sql SELECT FROM users"
```
