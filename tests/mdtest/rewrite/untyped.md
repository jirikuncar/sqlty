# Rewrite: UNTYPED Sentinel

Row-returning queries whose row type can't be inferred (`VALUES`,
unparseable SQL) are left as plain strings by default. With
`untyped = "sentinel"` they are wrapped as `SQL[UNTYPED](...)`, so type
checkers reject treating their rows as a concrete type. Statements that
return no rows, and the `"--sql SELECT ..."` comment form, stay unwrapped.

## Sentinel

Row-returning queries are wrapped as `SQL[UNTYPED]` only with the sentinel; the default, the
wrapped `SELECT x, y FROM pairs` and the `UNTYPED` import are the first examples of
[Untyped queries](../../../docs/guide/untyped.md).

```toml
[tool.sqlty]
untyped = "sentinel"
```

### Queries that cannot be parsed are wrapped

A syntax error or a half-written statement has no row type either.

```python
q = "--sql\nSELECT id::INTEGER FROM users"
d = "--sql\nSELEC id FROM users"
e = "--sql\nSELECT id FROM"
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty import UNTYPED
# rewritten-file: q = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# rewritten-file: d = SQL[UNTYPED]("--sql\nSELEC id FROM users")
# rewritten-file: e = SQL[UNTYPED]("--sql\nSELECT id FROM")
```

### Statements without rows stay unwrapped

DML without `RETURNING`, DDL and transaction control return no rows. The space form is a SQL
comment, and an empty query is no query.

```python
i = "--sql\nINSERT INTO users (id) VALUES (1)"
u = "--sql\nUPDATE users SET name = 'x'"
d = "--sql\nDROP TABLE users"
b = "--sql\nBEGIN"
s = "--sql SELECT x, y FROM pairs"
e = "--sql\n"
# rewritten: i = "--sql\nINSERT INTO users (id) VALUES (1)"
# rewritten: u = "--sql\nUPDATE users SET name = 'x'"
# rewritten: d = "--sql\nDROP TABLE users"
# rewritten: b = "--sql\nBEGIN"
# rewritten: s = "--sql SELECT x, y FROM pairs"
# rewritten: e = "--sql\n"
```

### An existing wrapper is left alone

```python
from sqlty import SQL
from sqlty import UNTYPED
q = SQL[UNTYPED]("--sql\nSELECT x, y FROM pairs")
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty import UNTYPED
# rewritten-file: q = SQL[UNTYPED]("--sql\nSELECT x, y FROM pairs")
```

### Aliased import

```toml
[tool.sqlty]
untyped = "sentinel"
import-style = "from sqlty import SQL as Q"
```

```python
q = "--sql\nSELECT x, y FROM pairs"
# rewritten-file: from sqlty import SQL as Q
# rewritten-file: from sqlty import UNTYPED
# rewritten-file: q = Q[UNTYPED]("--sql\nSELECT x, y FROM pairs")
```

### Module import

```toml
[tool.sqlty]
untyped = "sentinel"
import-style = "import sqlty"
```

```python
q = "--sql\nSELECT x, y FROM pairs"
# rewritten-file: import sqlty
# rewritten-file: q = sqlty.SQL[sqlty.UNTYPED]("--sql\nSELECT x, y FROM pairs")
```

### Module alias

```toml
[tool.sqlty]
untyped = "sentinel"
import-style = "import sqlty as sy"
```

```python
q = "--sql\nSELECT x, y FROM pairs"
# rewritten-file: import sqlty as sy
# rewritten-file: q = sy.SQL[sy.UNTYPED]("--sql\nSELECT x, y FROM pairs")
```
