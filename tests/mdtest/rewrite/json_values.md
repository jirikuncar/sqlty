# JSON values of unknown shape

With `json-types = "sqlty.JSON"`, `rewrite` types PostgreSQL JSON whose shape the query does
not spell out as `sqlty.JSON`, and JSON of known shape as with `"typing.TypedDict"`.

```toml
[tool.sqlty]
json-types = "sqlty.JSON"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE events (id SERIAL PRIMARY KEY, data JSONB NOT NULL, meta JSON, note TEXT);
```

## Columns, operators and set-returning functions

`sqlty.JSON` admits `None`, so a nullable `meta` gets no `| None`. `->>` returns text.

```python
q = "--sql\nSELECT id, data, meta FROM events"
r = "--sql\nSELECT data->'items' AS items, data #> '{a,b}' AS ab, data->>'x' AS x FROM events"
s = "--sql\nSELECT jsonb_array_elements(data->'items') AS item FROM events"
# rewritten-file: import sqlty
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[int, sqlty.JSON, sqlty.JSON]]("--sql\nSELECT id, data, meta FROM events")
# rewritten-file: r = SQL[tuple[sqlty.JSON, sqlty.JSON, str | None]]("--sql\nSELECT data->'items' AS items, data #> '{a,b}' AS ab, data->>'x' AS x FROM events")
# rewritten-file: s = SQL[tuple[sqlty.JSON]]("--sql\nSELECT jsonb_array_elements(data->'items') AS item FROM events")
```

## Inside a generated TypedDict

```python
q = "--sql\nSELECT jsonb_build_object('id', id, 'data', data, 'meta', meta, 'empty', '[]'::jsonb) AS doc FROM events"
# rewritten-file: import sqlty
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Doc(typing.TypedDict):
# rewritten-file:     id: int
# rewritten-file:     data: sqlty.JSON
# rewritten-file:     meta: sqlty.JSON
# rewritten-file:     empty: list[sqlty.JSON]
# rewritten-file:
# rewritten-file:
# rewritten-file: q = SQL[tuple[Doc]]("--sql\nSELECT jsonb_build_object('id', id, 'data', data, 'meta', meta, 'empty', '[]'::jsonb) AS doc FROM events")
```

## An `import typing` line in a string is kept

```python
"""
import typing
"""
q = "--sql\nSELECT data FROM events"
# rewritten-file: """
# rewritten-file: import typing
# rewritten-file: """
# rewritten-file: import sqlty
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[sqlty.JSON]]("--sql\nSELECT data FROM events")
```

## The module import style

```toml
[tool.sqlty]
json-types = "sqlty.JSON"
schema = "schema.sql"
import-style = "import sqlty as sy"
```

```python
q = "--sql\nSELECT id, data FROM events"
# rewritten-file: import sqlty as sy
# rewritten-file: q = sy.SQL[tuple[int, sy.JSON]]("--sql\nSELECT id, data FROM events")
```

## Strip removes the import

```python
import sqlty
from sqlty import SQL

q = SQL[tuple[int, sqlty.JSON]]("--sql\nSELECT id, data FROM events")
# stripped: q = "--sql\nSELECT id, data FROM events"
```

## check --fix types the strings it wraps

```python
q = "--sql\nSELECT data FROM events"
# fixed: import sqlty
# fixed: from sqlty import SQL
# fixed: q = SQL[tuple[sqlty.JSON]]("--sql\nSELECT data FROM events")
```

## A row type written by hand is not reported

```python
import typing

from sqlty import JSON, SQL

q = SQL[tuple[typing.Any, JSON]]("--sql\nSELECT data, meta FROM events")
# error:
```

## asyncpg returns JSON as text

```toml
[tool.sqlty]
json-types = "sqlty.JSON"
schema = "schema.sql"
driver = "asyncpg"
```

```python
q = "--sql\nSELECT data, meta FROM events"
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[str, str | None]]("--sql\nSELECT data, meta FROM events")
```

## Other dialects keep `typing.Any`

Only PostgreSQL drivers decode JSON; the others return it as text.

### SQLite

```toml
[tool.sqlty]
json-types = "sqlty.JSON"
schema = "schema.sql"
dialect = "sqlite"
```

```python
q = "--sql\nSELECT data FROM events"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[typing.Any]]("--sql\nSELECT data FROM events")
```

### MySQL

```toml
[tool.sqlty]
json-types = "sqlty.JSON"
schema = "schema.sql"
dialect = "mysql"
```

```python
q = "--sql\nSELECT JSON_OBJECT('id', id, 'data', data) AS doc FROM events"
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class Doc(typing.TypedDict):
# rewritten-file:     id: int
# rewritten-file:     data: typing.Any
# rewritten-file:
# rewritten-file:
# rewritten-file: q = SQL[tuple[Doc]]("--sql\nSELECT JSON_OBJECT('id', id, 'data', data) AS doc FROM events")
```
