# String literals as the input of a type

PostgreSQL turns a string literal into a value while it parses the query, so text the type's
input function refuses fails before any row is read.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE files (id INT PRIMARY KEY, data BYTEA, doc JSONB, flags BIT(3), during TSTZRANGE, tags TEXT[], sizes INT[]);
```

## Casts

```python
from sqlty import SQL

# error: [rejected-query] "`'x'` is not valid input for PostgreSQL `uuid`"
a = SQL("--sql\nSELECT 'x'::uuid AS a")
# error: [rejected-query] "`'99999999999'` is not valid input for PostgreSQL `integer`"
b = SQL("--sql\nSELECT CAST('99999999999' AS INT) AS a")
# error: [rejected-query] "`'2026-13-01'` is not valid input for PostgreSQL `date`"
c = SQL("--sql\nSELECT DATE '2026-13-01' AS a")
# error: [rejected-query] "`'{a}'` is not valid input for PostgreSQL `jsonb`"
d = SQL("--sql\nSELECT id FROM files WHERE doc @> '{a}'::jsonb")
# error: [rejected-query] "`'102'` is not valid input for PostgreSQL `bit`"
e = SQL("--sql\nSELECT id FROM files WHERE flags = '102'::bit(3)")
# error: [rejected-query] "`'[2025-02-01,2025-01-01)'` is not valid input for PostgreSQL `tstzrange`"
f = SQL("--sql\nSELECT id FROM files WHERE during && '[2025-02-01,2025-01-01)'::tstzrange")
# error: [rejected-query] "`'{a,b'` is not valid input for PostgreSQL `text[]`"
g = SQL("--sql\nSELECT id FROM files WHERE tags = '{a,b'::text[]")
# error: [rejected-query] "`'{1,a}'` is not valid input for PostgreSQL `integer[]`"
h = SQL("--sql\nUPDATE files SET sizes = '{1,a}'::int[] WHERE id = 1")
# error: [rejected-query] "`'one'` is not valid input for PostgreSQL `integer`"
i = SQL("--sql\nWITH one AS (SELECT id FROM files WHERE id = 'one'::int) SELECT id FROM one")
# error: [rejected-query] "`'x'` is not valid input for PostgreSQL `integer`"
j = SQL("--sql\nINSERT INTO files (id) VALUES ('x'::int)")
# error: [rejected-query] "`'x'` is not valid input for PostgreSQL `integer`"
k = SQL("--sql\nSELECT id FROM files LIMIT 'x'::int")
# error: [rejected-query] "`'x'` is not valid input for PostgreSQL `integer`"
l = SQL("--sql\nSELECT g FROM generate_series(1, 'x'::int) AS g")
# error: [rejected-query] "`'{a}'` is not valid input for PostgreSQL `jsonb`"
# error: [rejected-query] "`'{b}'` is not valid input for PostgreSQL `jsonb`"
m = SQL("--sql\nSELECT $${a}$$::jsonb AS a, E'{b}'::jsonb AS b")

j1 = SQL("--sql\nSELECT '{1,2}'::int[] AS b, JSONB '{}' AS d FROM files WHERE during && '[2025-01-01,)'::tstzrange AND flags = 'b101'::bit(3)")
j2 = SQL("--sql\nSELECT 'today'::date AS a, 'infinity'::timestamptz AS b, 'anything'::text AS c, '12.5'::varchar(2) AS d")
# error:
```

## Compared and written values

```python
from sqlty import SQL

# error: [rejected-query] "`'[1,]'` is not valid input for PostgreSQL `jsonb`"
a = SQL("--sql\nSELECT id FROM files WHERE doc = '[1,]'")
# error: [rejected-query] "`'{1'` is not valid input for PostgreSQL `integer[]`"
b = SQL("--sql\nINSERT INTO files (id, sizes) VALUES (1, '{1')")
c = SQL("--sql\nSELECT doc - 'key' AS a, doc -> 'key' AS b FROM files WHERE doc ? 'key'")
# error:
```

## Text the client changes first

psycopg2 puts a parameter inside the quotes, and SQLAlchemy's `text()` reads `\:` as a colon.

```python
from sqlty import SQL

a = SQL("--sql\nSELECT now() - '%s days'::interval AS a")
b = SQL("--sql\nSELECT id FROM files WHERE sizes = '{%s}'")
c = SQL("--sql\nSELECT '{\"a\"\\:1}'::jsonb AS a")
# error:
```

## Other databases read the text themselves

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

a = SQL("--sql\nSELECT CAST('x' AS DATE) AS a")
# error:
```
