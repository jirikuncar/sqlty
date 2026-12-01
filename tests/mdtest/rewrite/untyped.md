# Rewrite: UNTYPED Sentinel

Row-returning queries whose row type can't be inferred (`VALUES`,
unparseable SQL) are left as plain strings by default. With
`untyped = "sentinel"` they are wrapped as `SQL[UNTYPED](...)`, so type
checkers reject treating their rows as a concrete type. Statements that
return no rows, and the `"--sql SELECT ..."` comment form, stay unwrapped.

## Default: uninferable query is left unwrapped

```python
q = "--sql\nSELECT x, y FROM pairs"
# rewritten: q = "--sql\nSELECT x, y FROM pairs"
```

## Sentinel

```toml
[tool.sqlty]
untyped = "sentinel"
```

### An uninferable query is wrapped as SQL[UNTYPED]

```python
q = "--sql\nSELECT x, y FROM pairs"
# rewritten: q = SQL[UNTYPED]("--sql\nSELECT x, y FROM pairs")
```

### Statements without rows stay unwrapped

DML without `RETURNING` returns no rows.

```python
q = "--sql\nDELETE FROM users WHERE id = 1"
i = "--sql\nINSERT INTO users (id) VALUES (1)"
u = "--sql\nUPDATE users SET name = 'x'"
# rewritten: q = "--sql\nDELETE FROM users WHERE id = 1"
# rewritten: i = "--sql\nINSERT INTO users (id) VALUES (1)"
# rewritten: u = "--sql\nUPDATE users SET name = 'x'"
```

So do DDL and transaction control.

```python
c = "--sql\nCREATE TABLE users (id INTEGER)"
d = "--sql\nDROP TABLE users"
b = "--sql\nBEGIN"
# rewritten: c = "--sql\nCREATE TABLE users (id INTEGER)"
# rewritten: d = "--sql\nDROP TABLE users"
# rewritten: b = "--sql\nBEGIN"
```

The space form is a SQL comment, and an empty query is no query.

```python
q = "--sql SELECT x, y FROM pairs"
# rewritten: q = "--sql SELECT x, y FROM pairs"
```

```python
q = "--sql\n"
# rewritten: q = "--sql\n"
```

### Inferable queries keep their row type

`RETURNING` makes the row type of DML inferable.

```python
q = "--sql\nDELETE FROM users RETURNING id::INTEGER"
# rewritten: q = SQL[tuple[int]]("--sql\nDELETE FROM users RETURNING id::INTEGER")
```

```python
q = "--sql\nSELECT id::INTEGER FROM users"
d = "--sql\nSELEC id FROM users"
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty import UNTYPED
# rewritten-file: q = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# rewritten-file: d = SQL[UNTYPED]("--sql\nSELEC id FROM users")
```

### Imports

`UNTYPED` is imported next to `SQL`.

```python
q = "--sql\nSELECT id FROM"
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty import UNTYPED
# rewritten-file: q = SQL[UNTYPED]("--sql\nSELECT id FROM")
```

An existing `SQL[UNTYPED]` wrapper is left alone.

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
