# Unknown table functions

A function in `FROM` that is neither one of the dialect's built-ins nor one the schema defines is
`unknown-function`, with the table function it most likely misspells, which `--fix` writes.
Without a close name the function may be an extension's the schema does not declare, so
`unsupported-syntax` still says sqlty does not read its rows.

## PostgreSQL

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
CREATE FUNCTION active_users() RETURNS TABLE (id INTEGER) LANGUAGE sql AS $$ SELECT id FROM users $$;
```

A misspelling is at most two typos: a longer name that holds a built-in's, such as
an extension's `each` or a helper the schema does not declare, gets no suggestion and no fix.
A function with a column definition list, and one qualified with `pg_catalog`, are checked
too. A built-in, a function the schema defines and a qualified name are not reported.

```python
from sqlty import SQL

# error: [unknown-function] "table function `generate_seriez` is not known to sqlty; did you mean `generate_series`?"
q = SQL("--sql\nSELECT * FROM generate_seriez(1, 3)")
# error: [stale-rewrite] "Source has --sql strings that aren't wrapped in SQL[T]"
# error: [unknown-function] "table function `jsonb_each_txt` is not known to sqlty; did you mean `jsonb_each_text`?"
r = SQL("--sql\nSELECT u.id FROM users u CROSS JOIN LATERAL jsonb_each_txt(u.name::jsonb) AS e")
# error: [unknown-function] "table function `no_such_rows` is not known to sqlty"
# error: [unsupported-syntax] "`*` reads table function no_such_rows, which sqlty does not read the columns of"
s = SQL("--sql\nSELECT * FROM no_such_rows(1)")
# error: [unknown-function] "table function `each` is not known to sqlty"
# error: [unsupported-syntax] "column `key` may come from table function each, which sqlty does not read the columns of"
each = SQL[tuple[str]]("--sql\nSELECT e.key FROM users u, each(u.name::hstore) AS e")
# error: [unknown-function] "table function `my_generate_series_helper` is not known to sqlty"
helper = SQL[tuple[int]]("--sql\nSELECT n FROM my_generate_series_helper(1) AS n")
# error: [unknown-function] "table function `json_to_recordsett` is not known to sqlty"
definition_list = SQL[tuple[int | None]]("--sql\nSELECT t.a FROM users u, json_to_recordsett(u.name::json) AS t(a int)")
# error: [unknown-function] "table function `pg_catalog.generate_seriez` is not known to sqlty; did you mean `generate_series`?"
qualified = SQL[tuple[int]]("--sql\nSELECT n FROM pg_catalog.generate_seriez(1, 3) AS n")
# error: [select-star] "SELECT * used — expand to explicit column list"
builtin = SQL[tuple[int]]("--sql\nSELECT * FROM generate_series(1, 3)")
# error: [select-star] "SELECT * used — expand to explicit column list"
defined = SQL[tuple[int | None]]("--sql\nSELECT * FROM active_users()")
# error: [unsupported-syntax] "`*` reads table function rows_of, which sqlty does not read the columns of"
other_schema = SQL("--sql\nSELECT * FROM other.rows_of(1)")
qualified_builtin = SQL[tuple[int]]("--sql\nSELECT n FROM pg_catalog.generate_series(1, 3) AS n")
```

`--fix` writes the suggested name:

```python
from sqlty import SQL

q = SQL("--sql\nSELECT * FROM generate_seriez(1, 3)")
# fixed: from sqlty import SQL
# fixed:
# fixed: q = SQL[tuple[int]]("--sql\nSELECT * FROM generate_series(1, 3)")
```

```python
from sqlty import SQL

q = SQL[tuple[int]]("--sql\nSELECT n FROM pg_catalog.generate_seriez(1, 3) AS n")
# fixed: from sqlty import SQL
# fixed:
# fixed: q = SQL[tuple[int]]("--sql\nSELECT n FROM pg_catalog.generate_series(1, 3) AS n")
```

A name with no close built-in is no misspelling: it is reported and left as written.

```python
from sqlty import SQL

# error: [unknown-function] "table function `my_generate_series_helper` is not known to sqlty"
q = SQL[tuple[int]]("--sql\nSELECT n FROM my_generate_series_helper(1) AS n")
# fixed: from sqlty import SQL
# fixed:
# fixed: q = SQL[tuple[int]]("--sql\nSELECT n FROM my_generate_series_helper(1) AS n")
```

## DuckDB

```toml
[tool.sqlty]
dialect = "duckdb"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

# error: [unsupported-syntax] "`*` reads table function read_csvv, which sqlty does not read the columns of"
q = SQL("--sql\nSELECT * FROM read_csvv('users.csv')")
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

# error: [unknown-function] "table function `generate_series` is not known to sqlty"
# error: [unsupported-syntax] "`*` reads table function generate_series, which sqlty does not read the columns of"
q = SQL("-- sql\nSELECT * FROM generate_series(1, 3)")
```

## SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

# error: [unknown-function] "table function `generate_seriez` is not known to sqlty; did you mean `generate_series`?"
q = SQL("--sql\nSELECT * FROM generate_seriez(1, 3)")
# error: [unknown-function] "table function `json_eaach` is not known to sqlty; did you mean `json_each`?"
r = SQL("--sql\nSELECT key FROM json_eaach('{}')")
```

```python
from sqlty import SQL

# error:
q = SQL("--sql\nSELECT key FROM json_each('{}')")
r = SQL("--sql\nSELECT key FROM json_tree('{}', '$.a')")
```

A pragma's table function, `pragma_table_info`, is known too, though sqlty does not read its
columns.

```python
from sqlty import SQL

# error: [unsupported-syntax] "column `name` may come from table function pragma_table_info, which sqlty does not read the columns of"
q = SQL[tuple[str]]("--sql\nSELECT name FROM pragma_table_info('users')")
```

## Dialects without a function catalog

ClickHouse has no function catalog, so its table functions are not checked.

```toml
[tool.sqlty]
dialect = "clickhouse"
```

```python
from sqlty import SQL

# error: [unsupported-syntax] "`*` reads table function generate_seriez, which sqlty does not read the columns of"
q = SQL("--sql\nSELECT * FROM generate_seriez(1, 3)")
```
