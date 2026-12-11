# Names without a schema, in other dialects and through views

Without a schema no name is guessed; each dialect, view, system column, star and composite column resolves names as its database does.

## Without a schema nothing is guessed

```toml
[tool.sqlty.rules]
unknown-table = "error"
unknown-column = "error"
ambiguous-column = "error"
unknown-function = "error"
unknown-type = "error"
```

```python
from sqlty import SQL

# error:
a = SQL[tuple[int]]("--sql\nSELECT nope FROM missing")
# error:
b = SQL[tuple[int]]("--sql\nSELECT id FROM a JOIN b ON a.x = b.x")
# error:
c = SQL[tuple[int]]("--sql\nSELECT my_udf(1)")
# error:
d = SQL[tuple[str]]("--sql\nSELECT 'x'::mood")
```

## Other dialects

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"

[tool.sqlty.rules]
unknown-column = "error"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

A double-quoted name that is not a column is a string literal in SQLite.

```python
from sqlty import SQL

# error:
a = SQL[tuple[str]]('--sql\nSELECT "nope" FROM users')
# error: [unknown-column] "column `nope` does not exist in `users`"
b = SQL[tuple[str]]("--sql\nSELECT nope FROM users")
```

## Views

A view column the view's own query leaves untyped is explained where it is read.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
unknown-table = "error"
unknown-column = "error"
unsupported-syntax = "error"
select-star = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
CREATE VIEW typed AS SELECT id, name FROM users;
CREATE VIEW opaque AS SELECT id, 1 OPERATOR(pg_catalog.+) 1 AS day FROM users;
```

```python
from sqlty import SQL

# error:
a = SQL[tuple[int | None, str | None]]("--sql\nSELECT id, name FROM typed")
# error: [unsupported-syntax] "view column `opaque.day` is not typed"
b = SQL[tuple[object]]("--sql\nSELECT day FROM opaque")
# error: [unknown-column] "column `nope` does not exist in `typed`"
c = SQL[tuple[int]]("--sql\nSELECT nope FROM typed")
```

## System columns and ONLY

Columns every table has, and PostgreSQL's `FROM ONLY`, are not unknown.

### postgres

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
unknown-table = "error"
unknown-column = "error"
unsupported-syntax = "error"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT tableoid FROM users")
b = SQL[tuple[str, str, str, str, str]]("--sql\nSELECT ctid, xmin, xmax, cmin, cmax FROM users")
# error: [unknown-column] "column `oid` does not exist in `users`"
oid = SQL[tuple[int]]("--sql\nSELECT oid FROM users")
# error: [narrow-type] "SQL[tuple[int, int]] should be SQL[tuple[int | None, str]]"
c = SQL[tuple[int, int]]("--sql\nSELECT u.id, u.ctid FROM users u")
# error: [narrow-type] "SQL[tuple[int]] should be SQL[tuple[int | None]]"
d = SQL[tuple[int]]("--sql\nSELECT id FROM ONLY users")
# error: [narrow-type] "SQL[tuple[int]] should be SQL[tuple[int | None]]"
e = SQL[tuple[int]]("--sql\nSELECT users.id FROM ONLY users")
# error: [unknown-column] "column `rowid` does not exist in `users`"
f = SQL[tuple[int]]("--sql\nSELECT rowid FROM users")
```

### sqlite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"

[tool.sqlty.rules]
unknown-table = "error"
unknown-column = "error"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

# error:
a = SQL[tuple[int, int, int]]("--sql\nSELECT rowid, oid, _rowid_ FROM users")
# error: [unknown-column] "column `ctid` does not exist in `users`"
b = SQL[tuple[int]]("--sql\nSELECT ctid FROM users")
```

## Stars

A column a star lists without a type is explained like a named one.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
unknown-type = "error"
unsupported-syntax = "error"
select-star = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE a (id INTEGER, g RASTER);
CREATE VIEW opaque AS SELECT id, 1 OPERATOR(pg_catalog.+) 1 AS day FROM a;
```

```python
from sqlty import SQL

# error: [unknown-type] "column `a.g` has type `RASTER`, which has no Python type"
x = SQL[tuple[int, str]]("--sql\nSELECT * FROM a")
# error: [unknown-type] "column `a.g` has type `RASTER`, which has no Python type"
y = SQL[tuple[int, str]]("--sql\nSELECT a.* FROM a CROSS JOIN generate_series(1, 3) AS g(x)")
# error: [unsupported-syntax] "view column `opaque.day` is not typed by the view's query"
z = SQL[tuple[int, object]]("--sql\nSELECT * FROM opaque")
# error: [unknown-function] "table function `st_dump` is not known to sqlty"
# error: [unsupported-syntax] "`*` reads table function st_dump, which sqlty does not read the columns of"
w = SQL[tuple[int, str, int]]("--sql\nSELECT * FROM a, ST_Dump(a.g) AS k")
```

## Composite fields

A composite column is a `tuple` of its fields, each of which can be NULL, and
a field read from it, `(p).x`, has the field's type; neither is reported.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.rules]
unknown-type = "error"
```

`schema.sql`:

```sql
CREATE TYPE point2 AS (x INTEGER, y INTEGER);
CREATE TABLE shapes (id INTEGER PRIMARY KEY, p point2);
```

```python
from sqlty import SQL

a = SQL[tuple[int | None]]("--sql\nSELECT (p).x AS x FROM shapes")
b = SQL[tuple[int | None]]("--sql\nSELECT (shapes.p).y AS y FROM shapes")
c = SQL[tuple[tuple[int | None, int | None] | None]]("--sql\nSELECT p FROM shapes")

# A field of a whole-row reference, `(s).id`, has the column's type. The row
# itself is not reported, like `NULL` and placeholders.
w1 = SQL[tuple[int, int | None]]("--sql\nSELECT (s).id AS id, ((s).p).x AS x FROM shapes s")
w2 = SQL[tuple[object]]("--sql\nSELECT s FROM shapes s")
```
