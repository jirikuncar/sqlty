# Rewrite Edge Cases

Which strings `rewrite` wraps, and the quoting and syntax corners where it must leave a string alone.

## Query with datetime type adds SQL wrapper

```python
q = "--sql\nSELECT created_at::TIMESTAMP FROM users"
# rewritten: q = SQL[tuple[datetime.datetime]]("--sql\nSELECT created_at::TIMESTAMP FROM users")
```

## Left unwrapped

Invalid SQL, an empty string and a bare marker are not wrapped.

```python
q = "--sql\nNOT VALID SQL"
# rewritten: q = "--sql\nNOT VALID SQL"
```

```python
q = ""
# rewritten: q = ""
```

```python
q = "--sql"
# rewritten: q = "--sql"
```

So are statements that return no rows: DML without `RETURNING`, and DDL.

```python
q = "--sql\nUPDATE users SET name = 'x'"
# rewritten: q = "--sql\nUPDATE users SET name = 'x'"
```

```python
q = "--sql\nINSERT INTO users (name) VALUES ('x')"
# rewritten: q = "--sql\nINSERT INTO users (name) VALUES ('x')"
```

```python
q = "--sql\nDELETE FROM users"
# rewritten: q = "--sql\nDELETE FROM users"
```

```python
q = "--sql\nCREATE TABLE t (id INT)"
# rewritten: q = "--sql\nCREATE TABLE t (id INT)"
```

With `RETURNING`, DML has rows and is wrapped.

```python
q = "--sql\nUPDATE users SET name = 'x' RETURNING id::INTEGER"
# rewritten: q = SQL[tuple[int]]("--sql\nUPDATE users SET name = 'x' RETURNING id::INTEGER")
```

A query passed straight to a Django manager's `raw()` is left alone too: `raw()` yields
model instances, not the tuples `SQL[T]` would promise. Its SQL and parameters are still
checked.

```python
users = User.objects.raw("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# rewritten: users = User.objects.raw("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

## Single-quoted string

```python
q = '--sql\nSELECT id::INTEGER FROM users'
# rewritten: q = SQL[tuple[int]]('--sql\nSELECT id::INTEGER FROM users')
```

## Space after --sql makes entire line a SQL comment

`--sql SELECT ...` with a space is a SQL comment — the parser sees an
empty query, so the string is not wrapped:

```python
q = "--sql SELECT id::INTEGER FROM users"
# rewritten: q = "--sql SELECT id::INTEGER FROM users"
```

## Strings after an f-string or t-string are still wrapped

```toml
[tool.sqlty]
python-version = "3.14"
```

T-strings parse from Python 3.14 (`r[hosts.python.versions]`, syntax row).

The scan moves past prefixed literals, so their closing quote is not paired
with the next string's opening quote.

```python
table = "users"
f = f"--sql\nSELECT id FROM {table}"
t = t'--sql\nSELECT id FROM {table}'
q = "--sql\nSELECT id::INTEGER FROM users"
r = '--sql\nSELECT name::TEXT FROM users'
# rewritten-file: from sqlty import SQL
# rewritten-file: table = "users"
# rewritten-file: f = f"--sql\nSELECT id FROM {table}"
# rewritten-file: t = t'--sql\nSELECT id FROM {table}'
# rewritten-file: q = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# rewritten-file: r = SQL[tuple[str]]('--sql\nSELECT name::TEXT FROM users')
```

## Apostrophes in comments and escaped quotes hide no strings

A comment is skipped as a whole, and a backslash escapes the next character,
so neither opens a string that would swallow the next query.

```python
# it's a helper
a = 'it\'s'
q = "--sql\nSELECT id::INTEGER FROM users"
b = br'\'"'
r = '--sql\nSELECT name::TEXT FROM users'
# that's all
# rewritten-file: from sqlty import SQL
# rewritten-file: # it's a helper
# rewritten-file: a = 'it\'s'
# rewritten-file: q = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")
# rewritten-file: b = br'\'"'
# rewritten-file: r = SQL[tuple[str]]('--sql\nSELECT name::TEXT FROM users')
# rewritten-file: # that's all
```

## A `u` string is wrapped like a plain one

```python
q = u"--sql\nSELECT id::INTEGER FROM users"
# rewritten: q = SQL[tuple[int]](u"--sql\nSELECT id::INTEGER FROM users")
```

```python
from sqlty import SQL

q = SQL[tuple[int]](u"--sql\nSELECT id::INTEGER FROM users")
# stripped: q = u"--sql\nSELECT id::INTEGER FROM users"
```

## Escaped CRLF after the marker

A marker line may end with an escaped `\r\n`, as with `\n`.

```python
a = "--sql\r\nSELECT 1 AS n"
b = "--sql\nSELECT 1 AS n"
# rewritten: a = SQL[tuple[int]]("--sql\r\nSELECT 1 AS n")
# rewritten: b = SQL[tuple[int]]("--sql\nSELECT 1 AS n")
```

## `SELECT *` without a schema stays unwrapped

The columns of `*` are unknown, so there is no row type to write.

```python
q = "--sql\nSELECT * FROM users"
# rewritten: q = "--sql\nSELECT * FROM users"
```

### With the sentinel

```toml
[tool.sqlty]
untyped = "sentinel"
```

```python
q = "--sql\nSELECT * FROM users"
# rewritten: q = SQL[UNTYPED]("--sql\nSELECT * FROM users")
```

## Strings in a `case` pattern stay unwrapped

A pattern takes literals, not calls, so a query string there is left alone. Its
`if` guard and its body are expressions, and are wrapped.

```python
def kind(query: str, n: int) -> str:
    match query:
        case "--sql\nSELECT 1::INTEGER AS n" | ("--sql\nSELECT 2::INTEGER AS n"):
            return "one or two"
        case [x, "--sql\nSELECT 1::INTEGER AS n"] if x == "--sql\nSELECT 3::INTEGER AS n":
            return "pair"
        case _: return "--sql\nSELECT 4::INTEGER AS n"
case = "--sql\nSELECT 5::INTEGER AS n"
# rewritten: def kind(query: str, n: int) -> str:
# rewritten:     match query:
# rewritten:         case "--sql\nSELECT 1::INTEGER AS n" | ("--sql\nSELECT 2::INTEGER AS n"):
# rewritten:             return "one or two"
# rewritten:         case [x, "--sql\nSELECT 1::INTEGER AS n"] if x == SQL[tuple[int]]("--sql\nSELECT 3::INTEGER AS n"):
# rewritten:             return "pair"
# rewritten:         case _: return SQL[tuple[int]]("--sql\nSELECT 4::INTEGER AS n")
# rewritten: case = SQL[tuple[int]]("--sql\nSELECT 5::INTEGER AS n")
```
