---
description: "Reference for the SQLTy Python API: SQL[T], UNTYPED and t-string templates, the psycopg and rustmy driver helpers, and the sqlty.core analysis functions."
---

# Python API

## `sqlty`

```python
from sqlty import JSON, SQL, UNTYPED, SQLTemplate, row_form, sqlty
```

### `SQL[T]`

```python
class SQL[T](str): ...
```

A `str` subclass parameterized by the row type `T`. It adds no methods and
works anywhere a string works. `sqlty rewrite` creates instances:

```python
query = SQL[tuple[int, str]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

`T` is `tuple[...]` as inferred, a [row type](../guide/row-types.md) you
write, or [`UNTYPED`](#untyped). String operations return plain `str`.

### `SQLTemplate[T]`

```python
class SQLTemplate[T]:
    template: string.templatelib.Template
    def __init__(self, template: Template, /) -> None: ...
```

A [t-string](../guide/writing-queries.md#t-strings) query whose rows are `T`.
`Template` cannot be subclassed, so the template is kept in `template`: pass
that to a driver that runs templates (psycopg 3.3), or the whole query to
[`execute`](#sqltydriverspsycopg) and `scalar`. `sqlty rewrite` creates instances:

```pycon
>>> from sqlty import SQLTemplate, row_form
>>> user_id = 1
>>> query = SQLTemplate[tuple[int]](t"--sql\nSELECT id::INTEGER FROM users WHERE id = {user_id}")
>>> query.template.values
(1,)
>>> row_form(query)
tuple[int]
```

### `UNTYPED`

A [PEP 661](https://peps.python.org/pep-0661/) sentinel used as the row type
of a query SQLTy could not type: `SQL[UNTYPED]`. Type checkers reject using
its rows as a concrete type. See [Untyped queries](../guide/untyped.md).

### `JSON`

```python
type JSON = dict[str, JSON] | list[JSON] | str | int | float | bool | None
```

A decoded JSON value, what psycopg returns for a `json` or `jsonb` column. Unlike
`typing.Any`, the type checker makes you narrow it before use, and it admits `None`: a
`NOT NULL` `jsonb` column can still hold the JSON `null`. [`json-types =
"sqlty.JSON"`](configuration.md#json-types) makes `rewrite` write it. See
[JSON of unknown shape](../guide/json-shapes.md#json-of-unknown-shape).

### `row_form(query[, default])`

```python
def row_form[T](query: SQL[T] | SQLTemplate[T], /) -> TypeForm[T]: ...
def row_form[T, D](query: SQL[T] | SQLTemplate[T], default: D, /) -> TypeForm[T] | D: ...
```

Returns the `T` an instance was built with, read from `__orig_class__`:

```pycon
>>> from sqlty import SQL, row_form
>>> row_form(SQL[tuple[int, str]]("--sql\nSELECT 1::INTEGER, 'a'::TEXT"))
tuple[int, str]
>>> print(row_form(SQL("--sql\nSELECT 1::INTEGER"), None))
None
```

Plain strings, `SQL("...")`, annotation-only `q: SQL[T] = "..."` and
stripped sources carry no runtime type: `row_form` raises `TypeError` for
them unless `default` is given.

## `sqlty.drivers.psycopg`

Requires `sqlty[psycopg]`. See [psycopg](../guide/psycopg.md).

```python
from sqlty.drivers.psycopg import execute, row_factory, scalar
```

### `execute(conn, query, params=None)`

```python
def execute[T](conn: Connection[Any], query: SQL[T], params: Params | None = None) -> Cursor[T]: ...
```

Runs `query` on a new cursor whose row factory is
`row_factory(row_form(query))`, or `tuple_row` when the query has no runtime
row type.

### `row_factory(form)`

```python
def row_factory[T](form: TypeForm[T]) -> BaseRowFactory[T]: ...
```

| `form` | Returns |
|--------|---------|
| `tuple[...]` | `tuple_row` |
| `TypedDict`, `dict[...]` | `dict_row` |
| any other class (dataclass, `NamedTuple`, Pydantic model) | `class_row(form)` |
| a union of only `tuple[...]`, or of only `TypedDict` and `dict[...]` | `tuple_row`, `dict_row` |

Raises `TypeError` for anything else.

### `scalar(conn, query, [form,] params=None)`

```python
def scalar[T](conn: Connection[Any], query: SQL[tuple[T]], /, params: Params | None = None) -> T: ...
def scalar[T](conn: Connection[Any], query: LiteralString | SQL[Any], form: TypeForm[T], /, params: Params | None = None) -> T: ...
```

Returns the only column of the first row, typed from `SQL[tuple[T]]` or from
`form`. `form` accepts any type expression, including unions and `Literal`,
and is not checked at runtime. Raises `LookupError` when the query returns no
rows and `ValueError` when the row has more than one column.

## `sqlty.drivers.asyncpg`

Needs no extra: the helpers take any object with asyncpg's `fetch`, `fetchrow` and
`execute`, such as an `asyncpg.Connection` or `Pool`. asyncpg takes only an exact `str`
as a query, so they pass it `str(query)`; passing an `SQL[T]` to asyncpg itself raises
`TypeError: Expected str, got SQL`.

```python
from sqlty.drivers.asyncpg import execute, fetch, fetchrow, fetchval, row_builder
```

### `fetch(conn, query, *args, timeout=None)`

```python
async def fetch[T](conn: Executor, query: SQL[T] | Bound[T], *args: Any, timeout: float | None = None) -> list[T]: ...
```

Runs `query` with `args` as `$1`, `$2`, ... and builds each record with
`row_builder(row_form(query))`, or as a tuple when the query has no runtime row type.
A `Bound` from `SQL.bind` passes its parameters, a tuple or list, before `args`.
`conn` is an `Executor`: any object with asyncpg's `fetch`, `fetchrow` and `execute`.

### `fetchrow(conn, query, *args, timeout=None)`

Like `fetch`, for the first row: `T | None`.

### `fetchval(conn, query, *args, timeout=None)`

Returns the only column of the first row, typed from `SQL[tuple[T]]`. Raises
`LookupError` when the query returns no rows and `ValueError` when the row has more
than one column.

### `execute(conn, query, *args, timeout=None)`

Returns the status asyncpg returns, such as `"DELETE 1"`.

### `row_builder(form)`

| `form` | Builds a record as |
|--------|--------------------|
| `tuple[...]`, `NamedTuple` | its values in order |
| `TypedDict`, `dict[...]` | `dict(record)` |
| `Protocol` | a named tuple with every column as an attribute |
| any other class (dataclass, Pydantic model) | `form(**record)` |
| a union of only `tuple[...]`, or of only `TypedDict` and `dict[...]` | its values in order, `dict(record)` |

Raises `TypeError` for anything else.

## `sqlty.drivers.rustmy`

Requires `sqlty[rustmy]`. See [rustmy](../guide/rustmy.md).

```python
from sqlty.drivers.rustmy import execute, execute_async, scalar, scalar_async
```

### `execute(conn, query, params=None)`

```python
def execute[T](conn: rustmy.Connection, query: SQL[T], params: Params = None) -> Rows[T]: ...
async def execute_async[T](conn: rustmy.aio.Connection, query: SQL[T], params: Params = None) -> AsyncRows[T]: ...
```

Runs `query` on a new cursor, a `DictCursor` when `T` is a `TypedDict`, a `dict` or a
class other than a `tuple` or `Protocol`, and returns its rows as `T`: `fetchone`,
`fetchmany`, `fetchall` and iteration, as `Rows[T]` (`AsyncRows[T]`, awaited). `cursor`
is the rustmy cursor, and the rows close it on `close()` or at the end of a `with`
(`async with`) block. Both helpers pick `Cursor` or `DictCursor` themselves, whatever
`cursorclass` the connection was opened with, so the rows are read in full.

### `scalar(conn, query, [form,] params=None)`

```python
def scalar[T](conn: rustmy.Connection, query: SQL[tuple[T]], /, params: Params = None) -> T: ...
def scalar[T](conn: rustmy.Connection, query: LiteralString | SQL[Any], form: TypeForm[T], /, params: Params = None) -> T: ...
```

As `sqlty.drivers.psycopg.scalar`; `scalar_async` takes a `rustmy.aio.Connection`.

## `sqlty.core`

```python
from sqlty.core import (
    analyze_params,
    analyze_select,
    check_source,
    complete_source,
    expand_star,
    fix_source,
    highlight_source,
    infer_type,
    load_schema,
    returns_rows,
    rewrite_source,
    strip_source,
)
```

The functions behind the CLI, implemented by the Rust [engine](engine.md).
Use them to build your own tooling:

```pycon
>>> from sqlty.core import infer_type, rewrite_source, strip_source
>>> infer_type("SELECT id::INTEGER, name::TEXT FROM users")
'tuple[int, str]'
>>> infer_type("SELECT id FROM users", schema_sql="CREATE TABLE users (id INTEGER NOT NULL);")
'tuple[int]'
>>> source = rewrite_source('q = "--sql\\nSELECT 1::INTEGER"')
>>> print(source)
from sqlty import SQL
q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
>>> print(strip_source(source))
q = "--sql\nSELECT 1::INTEGER"
```

`analyze_params` types each placeholder (`%s`, `%(name)s`, `$1`, `?`, `:name`)
from its context. `nullable` is `False` for a parameter stored in a `NOT NULL`
column, so `None` is not a valid argument:

```pycon
>>> from sqlty.core import analyze_params
>>> schema = "CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL, age INTEGER)"
>>> for p in analyze_params("INSERT INTO users (id, name, age) VALUES (%s, %s, %s)", schema_sql=schema):
...     print(p.number, p.python_type, p.nullable)
1 int False
2 str False
3 int True
>>> analyze_params("SELECT name FROM users WHERE id = ANY(%(ids)s)", schema_sql=schema)
[ParamInfo(number=1, name='ids', python_type='list[int]', sql_type='ARRAY<INT>', nullable=None, cast=False, untyped_sql_type=None)]
```

`dialect` takes `postgres` (the default), `mysql`, `sqlite`, `mariadb`, `cockroachdb` or another
sqlparser dialect, in any case. An unknown name raises `ValueError` rather than
reading the query as generic SQL:

```pycon
>>> infer_type("SELECT 1::INTEGER", dialect="PostgreSQL")
'tuple[int]'
>>> infer_type("SELECT 1", dialect="postgress")  # doctest: +ELLIPSIS
Traceback (most recent call last):
ValueError: unknown dialect "postgress"; expected one of: postgres, mysql, sqlite, ...
```

`schema_sql` takes the schema's SQL text, or a `Schema` from `load_schema`.
Text is parsed once and cached, but each call still finds it by comparing the
whole text. When you check many queries against one schema, load it once and
pass the handle:

```pycon
>>> from sqlty.core import load_schema
>>> schema = load_schema("CREATE TABLE users (id INTEGER NOT NULL, name TEXT);")
>>> schema.dialect
'postgres'
>>> infer_type("SELECT id, name FROM users", schema_sql=schema)
'tuple[int, str | None]'
```

The functions that read a whole Python file take a `Settings`, the
[`[tool.sqlty]`](configuration.md) table of the project, as their second argument.
Its fields and defaults are those of the table: `dialect="postgres"`, `schema_sql=None`,
`rules=None`, `import_style=None`, `untyped=False`, `helpers=None`,
`query_variants=None`, `coerce_row_types=()`, `json_types="typing.Any"`,
`param_types=True` and `closed_params=False`. Each function reads the fields it needs:

```pycon
>>> import dataclasses
>>> from sqlty.core import Settings
>>> settings = Settings(dialect="sqlite", rules={"select-star": "error"})
>>> dataclasses.replace(settings, dialect="mysql").rules
{'select-star': 'error'}
```

`check_source`, `fix_source`, `breaking_source`, `complete_source` and `highlight_source`
also take a `ParsedSource(text, module)`, whose dotted `module` name resolves the file's
relative imports.

`check_source` returns what `sqlty check` reports. Each diagnostic carries the
UTF-8 byte offsets of what it is about, `start` to `end`, and the edits of
`sqlty check --fix` as `(start, end, replacement)`. Editors use them to underline
the row type, the query or the unknown name in it, and to offer the fix:

```pycon
>>> from sqlty.core import check_source
>>> source = 'q = SQL[tuple[int]]("--sql\\nSELECT 1.5::REAL")'
>>> [diagnostic] = check_source(source)
>>> diagnostic["rule"], diagnostic["message"]
('narrow-type', 'SQL[tuple[int]] should be SQL[tuple[float]]')
>>> source.encode()[diagnostic["start"] : diagnostic["end"]]
b'tuple[int]'
>>> diagnostic["fix"]
[(8, 18, 'tuple[float]')]
```

!!! note "Offsets count bytes, not characters"
    Slice `source.encode()`, not `source`: the two differ once a line holds a
    character outside ASCII.

`complete_source` lists the table, column and function names that complete at a 1-based
line and column (in characters) of a query string, with the bytes they replace.
A string is a query exactly when `check_source` checks it: a `--sql` marked string,
the argument of `SQL[T](...)`, or a string literal passed to a
[helper](../guide/helpers.md).
`sqlty complete FILE:LINE:COL` prints the same for scripts and agents:

```pycon
>>> from sqlty.core import Settings, complete_source
>>> settings = Settings(schema_sql="CREATE TABLE users (id INTEGER NOT NULL, name TEXT)")
>>> source = 'q = "--sql\\nSELECT u.na FROM users u"'
>>> found = complete_source(source, 1, source.index(".na") + 4, settings)
>>> found.items
[Completion(label='name', kind='column', detail='u', sql_type='TEXT', nullable=True)]
>>> source.encode()[found.start : found.end]
b'na'
```

`highlight_source` lists the SQL tokens to color in those same strings, as byte ranges.
`sqlty server` sends them as semantic tokens. A name is colored by what it resolves to in
the schema:

```pycon
>>> from sqlty.core import highlight_source
>>> source = 'q = "--sql\\nSELECT name FROM users WHERE id = %s"'
>>> [(source[h.start : h.end], h.kind) for h in highlight_source(source)]
[('--sql', 'comment'), ('SELECT', 'keyword'), ('FROM', 'keyword'), ('WHERE', 'keyword'), ('=', 'operator'), ('%s', 'parameter')]
>>> settings = Settings(schema_sql="CREATE TABLE users (id INT, name TEXT);")
>>> [(source[h.start : h.end], h.kind) for h in highlight_source(source, settings)][1:4]
[('SELECT', 'keyword'), ('name', 'property'), ('FROM', 'keyword')]
```

| Function | Returns |
|----------|---------|
| `load_schema(schema_sql, *, dialect="postgres", types=None)` | A parsed `Schema`, for any `schema_sql` argument; `types` is [`[tool.sqlty.types]`](configuration.md#types) |
| `infer_type(sql, *, dialect="postgres", schema_sql=None)` | Row type as a string, or `None` |
| `analyze_select(sql, *, dialect="postgres", schema_sql=None)` | Result columns as `ColumnInfo(name, python_type, sql_type)`, or `None` |
| `analyze_params(sql, *, dialect="postgres", schema_sql=None)` | Query parameters as `ParamInfo(number, name, python_type, sql_type, nullable, cast, untyped_sql_type)`, or `None` |
| `checks_names(dialect)` | Whether the dialect checks a schema's tables and columns against queries: `postgres`, `mysql`, `sqlite`, `mariadb` and `cockroachdb` do |
| `returns_rows(sql, *, dialect="postgres")` | Whether the statement yields rows (unparseable SQL counts) |
| `expand_star(sql, *, dialect="postgres", schema_sql=None)` | Query with `*` replaced by cast columns, or `None` |
| `rewrite_source(source, settings=Settings(), *, keep_lines=False)` | Rewritten source; `json_types="typing.TypedDict"` generates `TypedDict`s for JSON columns; `settings.helpers` types t-string fields as for `check_source` |
| `format_source(source, settings=Settings())` | Source with the query strings laid out by sqruff; only whitespace changes |
| `strip_source(source, settings=Settings())` | Stripped source, without generated `TypedDict`s |
| `fix_source(source, settings=Settings())` | Source with `sqlty check --fix` applied |
| `check_source(source, settings=Settings(), *, row_usage=None)` | List of diagnostics: `Diagnostic` dicts (`sqlty._lint.Diagnostic`, a `TypedDict`) with `rule`, `message`, `severity`, `line`, `start`, `end`, `fix`. `settings.helpers` is a `HelperIndex` of the project's modules (`index.add(module, source)`), so calls to their [helpers](../guide/helpers.md) are checked. With a `RowUsage` passed to the call of every module, `redundant-optional` is kept until `row_usage.filter(diagnostics)`, called once all are checked, drops the reports some checked query refutes |
| `breaking_source(source, settings, *, against_sql)` | The diagnostics `source` gets against `against_sql` but not against `settings.schema_sql`, as `sqlty breaking` reports them |
| `schema_skipped_objects(schema_sql, *, dialect="postgres")` | `(kind, name)` of schema tables, views and key or type statements that do not parse or pass the size limits |
| `complete_source(source, line, column, settings=Settings(), *, limit=200)` | `Completions(start, end, incomplete, items)` of `Completion(label, kind, detail, sql_type, nullable)` at the cursor, or `None` outside a checked query |
| `highlight_source(source, settings=Settings())` | `Highlight(start, end, kind, modifiers)` per SQL token of the checked queries, `kind` an LSP semantic token type (`keyword`, `function`, `string`, `number`, `comment`, `operator`, `parameter`, `class`, `interface`, `namespace`, `variable`, `property`, `type`), `modifiers` among `declaration`, `defaultLibrary`, `deprecated` |
| `helper_sites(parsed, helpers)` | `(lines, queries, rule, start)` per [helper](../guide/helpers.md) call of a `ParsedSource`: its first and last line when its strings need no `SQL[T]`, the queries it can run, the rule of a call that is not checked, and the byte offset of the string it passes as its query; `helpers` is a `HelperIndex` or `None` |
