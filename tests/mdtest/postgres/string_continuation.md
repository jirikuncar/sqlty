# PostgreSQL string continuation

String literals that only whitespace with a line break separates are one literal
([Lexical structure](https://www.postgresql.org/docs/current/sql-syntax-lexical.html#SQL-SYNTAX-STRINGS)).

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE items (id integer PRIMARY KEY, note text CHECK (note IN ('a'
  'b', 'c')));
COMMENT ON COLUMN items.id IS 'the '
  'key';
CREATE FUNCTION f(a int) RETURNS TABLE (x int, y text) LANGUAGE sql COST 5 ROWS 3 AS 'SELECT 1, '
  '''z''';
```

## One literal

```python
from sqlty import SQL

# rewritten: a = SQL[tuple[typing.Literal['ab']]]("""--sql
# rewritten: SELECT 'a'
# rewritten:   'b' AS x
# rewritten: """)
a = SQL("""--sql
SELECT 'a'
  'b' AS x
""")
```

```python
from sqlty import SQL

# rewritten: a = SQL[tuple[typing.Literal['ab'], typing.Literal['ab', 'c'] | None]]("""--sql
# rewritten: SELECT 'a' -- the first half
# rewritten:   -- and the second
# rewritten:
# rewritten:   'b' AS x, note FROM items
# rewritten: """)
a = SQL("""--sql
SELECT 'a' -- the first half
  -- and the second

  'b' AS x, note FROM items
""")
```

## In a schema

```python
from sqlty import SQL

q = SQL("--sql\nSELECT i<CURSOR>d FROM items")
# hover: Result column `id`: `int` (`INT`)
# hover:
# hover: the key
```

```python
from sqlty import SQL

# rewritten: q = SQL[tuple[int | None, str | None]]("--sql\nSELECT x, y FROM f(1)")
q = SQL("--sql\nSELECT x, y FROM f(1)")
```

## A date in two parts

The server reads the joined text.

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

```python
# error: [rejected-query] "`'2024-01-99'` is not valid input for PostgreSQL `date`"
a = """--sql
SELECT '2024-01-'
  '99'::date
"""
b = """--sql
SELECT '2024-01-'
  '09'::date
"""
```

## On one line

```python
# error: [unparsed-query] "found: 'b'"
q = "--sql\nSELECT 'a' 'b'"
```
