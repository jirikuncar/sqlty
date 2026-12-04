# Lint: name diagnostics

The rules `unknown-table`, `unknown-column`, `ambiguous-column`,
`unknown-function`, `unknown-type` and `unsupported-syntax` explain why a
result column is untyped. The first three are errors by default, the others
warnings (see the user guide in `docs/guide/name-diagnostics.md`).

## With a schema

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
cross-join = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, team_id INTEGER, "Mixed" TEXT, shape RASTER);
CREATE TABLE teams (id INTEGER PRIMARY KEY, title TEXT);
CREATE TABLE orders (id INTEGER, user_id INTEGER, total NUMERIC(10, 2));
```

### On by default

```python
from sqlty import SQL

# error: [unknown-table] "table `missing` is not defined in the schema"
q = SQL[tuple[int]]("--sql\nSELECT nope FROM missing")
```

### Enabled rules

```toml
[tool.sqlty.rules]
unknown-table = "error"
unknown-column = "error"
ambiguous-column = "error"
unknown-function = "error"
unknown-type = "error"
unsupported-syntax = "error"
select-star = "ignore"
```

#### Unknown tables and columns

PostgreSQL rejects a qualifier that names a schema table missing from `FROM`, and one that
names a table under its alias ("invalid reference to FROM-clause entry for table",
[Table and Column Aliases](https://www.postgresql.org/docs/17/queries-table-expressions.html#QUERIES-TABLE-ALIASES)).

A name close to one column of the tables it can come from gets a hint, and
`sqlty check --fix` writes that column instead.

```python
from sqlty import SQL

# error: [unknown-column] "column `nope` does not exist in `users`"
u1 = SQL[tuple[int]]("--sql\nSELECT nope FROM users")
# error: [unknown-column] "column `nope` does not exist in `u`"
u2 = SQL[tuple[int]]("--sql\nSELECT u.nope FROM users u")
# error: [unknown-table] "`x` is not a table or alias in the FROM clause"
u3 = SQL[tuple[int]]("--sql\nSELECT x.id FROM users u")
# error: [unknown-table] "table `missing` is not defined in the schema"
u4 = SQL[tuple[int]]("--sql\nSELECT id FROM missing")
# error: [unknown-table] "table `missing` is not defined in the schema"
u5 = SQL[tuple[int]]("--sql\nSELECT * FROM missing")
# error: [unknown-table] "table `missing` is not defined in the schema"
u6 = SQL[tuple[int]]("--sql\nINSERT INTO missing (a) VALUES (1) RETURNING a")

# A qualifier no FROM item names
# error: [unknown-table] "`users` is not a table or alias in the FROM clause; did you mean `u`?"
q1 = SQL[tuple[int]]("--sql\nSELECT users.id FROM users AS u")
# error: [unknown-table] "`users` is not a table or alias in the FROM clause"
q2 = SQL[tuple[int]]("--sql\nSELECT users.id FROM teams")
# error: [unknown-table] "`team` is not a table or alias in the FROM clause; did you mean `teams`?"
q3 = SQL[tuple[int]]("--sql\nSELECT id FROM teams WHERE team.id = 1")
# error: [unknown-table] "`users` is not a table or alias in the FROM clause; did you mean `u`?"
q4 = SQL[tuple[int]]("--sql\nSELECT u.id FROM users u JOIN teams t ON t.id = users.team_id")
# error: [unknown-table] "`users` is not a table or alias in the FROM clause; did you mean `u`?"
q5 = SQL[tuple[int]]("--sql\nSELECT u.id FROM users u ORDER BY users.name")
# error: [unknown-table] "`orders` is not a table or alias in the FROM clause"
q6 = SQL[tuple[int]]("--sql\nUPDATE users SET name = 'x' WHERE orders.id = 1 RETURNING id")
# error: [unknown-table] "`users` is not a table or alias in the FROM clause; did you mean `u`?"
q7 = SQL[tuple[int]]("--sql\nSELECT COUNT(*) FROM users u GROUP BY users.name")
# error: [unknown-table] "`users` is not a table or alias in the FROM clause; did you mean `u`?"
q8 = SQL[tuple[int | None]]("--sql\nSELECT u.team_id FROM users u GROUP BY u.team_id HAVING COUNT(users.id) > 1")
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
# error: [unknown-table] "`teams` is not a table or alias in the FROM clause"
q9 = SQL[tuple[int]]("--sql\nUPDATE users SET name = 'x' RETURNING teams.id")
# error: [unknown-table] "`teams` is not a table or alias in the FROM clause"
# error: [row-type-without-rows] "SQL[tuple[int]] should be SQL: the statement returns no rows"
q10 = SQL[tuple[int]]("--sql\nDELETE FROM users WHERE teams.id = 1")

# The target of `UPDATE`, `DELETE` and `INSERT`, the items of `UPDATE ... FROM` and `DELETE ...
# USING`, and an enclosing query's items are in scope.
s1 = SQL[tuple[int]]("--sql\nUPDATE users SET name = 'x' FROM teams WHERE teams.id = users.team_id RETURNING users.id")
s2 = SQL[tuple[int]]("--sql\nDELETE FROM users USING teams WHERE teams.id = users.team_id RETURNING users.id")
s3 = SQL[tuple[int]]("--sql\nINSERT INTO users (id, name) VALUES (1, 'a') RETURNING users.id")
s4 = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE EXISTS (SELECT 1 FROM teams WHERE teams.id = users.team_id)")

# An aggregate of a column the table lacks is untyped, `SUM` like the others.
# error: [unknown-column] "column `totl` does not exist in `orders`; did you mean `total`?"
g1 = SQL[tuple[int]]("--sql\nSELECT SUM(totl) FROM orders")
# error: [unknown-column] "column `totl` does not exist in `orders`; did you mean `total`?"
g2 = SQL[tuple[int]]("--sql\nSELECT AVG(totl) FROM orders")
# error: [unknown-column] "column `totl` does not exist in `o`; did you mean `total`?"
g3 = SQL[tuple[int]]("--sql\nSELECT SUM(o.totl) FROM orders o")
# an unaliased subquery has no name to show
# error: [unknown-column] "column `x` does not exist in the subquery"
g4 = SQL[tuple[int]]("--sql\nSELECT x FROM (SELECT 1)")

# error: [unknown-column] "column `surname` does not exist in `users`; did you mean `name`?"
c1 = SQL[tuple[int, str]]("--sql\nSELECT id, surname FROM users")
# error: [unknown-column] "column `titel` does not exist in `t`; did you mean `title`?"
c2 = SQL[tuple[int, str]]("--sql\nSELECT t.id, t.titel FROM teams t")
# error: [unknown-column] "column `nmae` does not exist in `users`; did you mean `name`?"
c3 = SQL[tuple[int, str]]("--sql\nSELECT id, nmae FROM users")

# No column is suggested when none is close, or when two are equally close.
# error: [unknown-column] "column `phone` does not exist in `users`"
n1 = SQL[tuple[int, str]]("--sql\nSELECT id, phone FROM users")
# error: [unknown-column] "column `xxxx_id` does not exist in `o`, `u`"
n2 = SQL[tuple[int]]("--sql\nSELECT xxxx_id FROM orders o JOIN users u ON u.id = o.user_id")
# error: [unknown-column] "column `idd` does not exist in `t`, `u`"
n3 = SQL[tuple[int]]("--sql\nSELECT idd FROM teams t JOIN users u ON u.team_id = t.id")
```

A query with `?` placeholders, which PostgreSQL reads once they are numbered, is underlined
where it is written.

```python
from sqlty import SQL

# error[76:80]: [unknown-column] "column `nmae` does not exist in `users`; did you mean `name`?"
q1 = SQL[tuple[int, str]]("--sql\nSELECT id, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, nmae FROM users WHERE id = ?")
```

The fixed query has a new type, which `stale-type` then writes too. A column whose name needs
quotes is written in them, unless the quote would end the Python string.

```python
from sqlty import SQL

a = SQL[tuple[int, str]]("--sql\nSELECT id, surname FROM users")
b = SQL[tuple[int, str]]("--sql\nSELECT t.id, t.titel FROM teams t")
c = SQL[tuple[int, str]]('--sql\nSELECT id, mixd FROM users')
d = SQL[tuple[int, str]]("--sql\nSELECT id, mixd FROM users")
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
# fixed: b = SQL[tuple[int, str | None]]("--sql\nSELECT t.id, t.title FROM teams t")
# fixed: c = SQL[tuple[int, str | None]]('--sql\nSELECT id, "Mixed" FROM users')
# fixed: d = SQL[tuple[int, str]]("--sql\nSELECT id, mixd FROM users")
```

##### MySQL

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE teams (id INTEGER PRIMARY KEY);
```

```python
from sqlty import SQL

# error: [unknown-table] "`users` is not a table or alias in the FROM clause; did you mean `u`?"
a = SQL[tuple[int]]("-- sql\nSELECT users.id FROM users AS u")
# error: [unknown-table] "`users` is not a table or alias in the FROM clause"
b = SQL[tuple[int]]("-- sql\nSELECT users.id FROM teams")
```

A `VALUES` row of an `INSERT` may read the columns of the table it inserts into.

```python
from sqlty import SQL

# error: [unknown-column] "column `nope` does not exist in `users`"
c = SQL("-- sql\nINSERT INTO users (id, name) VALUES (1, nope)")
# error:
d = SQL("-- sql\nINSERT INTO users (id, name) VALUES (1, CONCAT('u', id))")
```

##### SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

# error: [unknown-table] "`users` is not a table or alias in the FROM clause; did you mean `u`?"
a = SQL[tuple[int]]("--sql\nSELECT users.id FROM users AS u")
# error: [unknown-table] "`users` is not a table or alias in the FROM clause"
b = SQL[tuple[int]]("--sql\nSELECT users.id FROM teams")
```

###### A `VALUES` row of an `INSERT` reads no column

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```python
from sqlty import SQL

# error: [unknown-column] "column `nope` does not exist: the query has no FROM"
c = SQL("--sql\nINSERT INTO users (id, name) VALUES (1, nope)")
# error:
d = SQL("--sql\nINSERT INTO users (id, name) VALUES (1, 'a')")
```

##### DuckDB

sqlty does not check names in DuckDB, so neither is reported.

```toml
[tool.sqlty]
dialect = "duckdb"
```

```python
from sqlty import SQL

# error:
a = SQL[tuple[int]]("--sql\nSELECT users.id FROM users AS u")
b = SQL[tuple[int]]("--sql\nSELECT users.id FROM teams")
```

#### The closest table

A table name close to one table, view or CTE gets a hint, and `sqlty check --fix`
writes that name instead in a FROM or JOIN item, keeping its schema qualifier and
quotes. Only names sharing the first two characters are compared. A name inside a
longer one gets the hint but no fix: the table may be missing from the schema.

```python
from sqlty import SQL

# error: [unknown-table] "table `userz` is not defined in the schema; did you mean `users`?"
t1 = SQL[tuple[int]]("--sql\nSELECT id FROM userz")
# error: [unknown-table] "table `public.ordrs` is not defined in the schema; did you mean `orders`?"
t2 = SQL[tuple[int]]("--sql\nSELECT id FROM public.ordrs")
# error: [unknown-table] "table `teamz` is not defined in the schema; did you mean `teams`?"
t3 = SQL[tuple[int]]('--sql\nSELECT id FROM "teamz"')
# error: [unknown-table] "table `recnt` is not defined in the schema; did you mean `recent`?"
# error: [unused-cte] "CTE `recent` is never read"
t4 = SQL[tuple[int]]("--sql\nWITH recent AS (SELECT id FROM users) SELECT id FROM recnt")
# error: [unknown-table] "table `teams_archive` is not defined in the schema; did you mean `teams`?"
t5 = SQL[tuple[int]]("--sql\nSELECT id FROM teams_archive")

# No table is suggested when none is close, or when two are equally close.
# error: [unknown-table] "table `customers` is not defined in the schema"
n1 = SQL[tuple[int]]("--sql\nSELECT id FROM customers")
# error: [unknown-table] "table `usera` is not defined in the schema"
# error: [unused-cte] "CTE `userx` is never read"
n2 = SQL[tuple[int]]("--sql\nWITH userx AS (SELECT id FROM users) SELECT id FROM usera")
# error: [unknown-table] "table `u` is not defined in the schema"
n3 = SQL[tuple[int]]("--sql\nSELECT id FROM u")
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT id FROM userz")
b = SQL[tuple[int]]("--sql\nSELECT id FROM public.ordrs")
c = SQL[tuple[int]]('--sql\nSELECT id FROM "teamz"')
e = SQL[tuple[int]]("--sql\nSELECT id FROM teams_archive")
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL[tuple[int]]("--sql\nSELECT id FROM users")
# fixed: b = SQL[tuple[int | None]]("--sql\nSELECT id FROM public.orders")
# fixed: c = SQL[tuple[int]]('--sql\nSELECT id FROM "teams"')
# fixed: e = SQL[tuple[int]]("--sql\nSELECT id FROM teams_archive")
```

SQLite keeps the brackets of a quoted name:

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT id FROM [userz]")
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL[tuple[int]]("--sql\nSELECT id FROM [users]")
```

#### Names read by a statement

A result column's type often needs none of its names: `x IS NULL` is a boolean and
`x::int` an integer whatever `x` is. Every name it reads is still checked, in subqueries
too. A column of a type with no Python type is reported only where it is a result.

Their keys are checked like `WHERE`, except a result column named by its alias or
position, which `GROUP BY` and `ORDER BY` accept. PostgreSQL reads no aliases in `HAVING`.
A bare name in `ORDER BY` reads a result column first, aliased or not, so `id` in `g`
is `t.id` even though both tables have the column. Without such a result column, in `h`,
it reads the tables and is ambiguous.

A statement that returns no rows is checked too: the table it writes, the
columns it sets, and the names its values, conditions and source query read.

A query's `WHERE` and `JOIN ... ON` are checked as well, not only the columns
that shape its result. `UPDATE ... FROM` and `DELETE ... USING` read the joined
tables too.

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

```python
from sqlty import SQL

# A result column's type often needs none of its names, and every name it reads is still checked.
# error: [unknown-column] "column `nope` does not exist in `users`"
r1 = "--sql\nSELECT EXISTS (SELECT nope FROM users) AS found"
# error: [unknown-table] "table `missing` is not defined in the schema"
r2 = "--sql\nSELECT id IN (SELECT id FROM missing) AS listed FROM users"
# error: [unknown-column] "column `nmae` does not exist in `users`"
r3 = "--sql\nSELECT nmae IS NULL AS anonymous FROM users"
# error: [unknown-column] "column `idd` does not exist in `users`"
r4 = "--sql\nSELECT idd::INTEGER FROM users"
# error: [unknown-column] "column `nope` does not exist in `users`"
r5 = "--sql\nSELECT CASE WHEN nope THEN 1 END AS flag FROM users"
# error: [unknown-column] "column `nope` does not exist in `users`"
r6 = "--sql\nSELECT count(*) FILTER (WHERE nope) AS n FROM users"
# error: [unknown-column] "column `nope` does not exist in `users`"
r7 = "--sql\nSELECT row_number() OVER (ORDER BY nope) AS n FROM users"
r8 = "--sql\nSELECT shape IS NULL AS blank FROM users WHERE shape IS NOT NULL"

# GROUP BY, HAVING and ORDER BY.
# error: [unknown-column] "column `nmae` does not exist in `users`"
k1 = "--sql\nSELECT id FROM users ORDER BY nmae"
# error: [unknown-column] "column `nmae` does not exist in `users`"
k2 = "--sql\nSELECT name FROM users GROUP BY name, nmae"
# error: [unknown-column] "column `nope` does not exist in `users`"
k3 = "--sql\nSELECT name, count(*) AS n FROM users GROUP BY name HAVING count(nope) > 1"
# error: [unknown-column] "column `n` does not exist in `users`"
k4 = "--sql\nSELECT name, count(*) AS n FROM users GROUP BY name HAVING n > 1"
k5 = "--sql\nSELECT name AS label, count(*) AS n FROM users GROUP BY label ORDER BY n DESC, 1"
k6 = "--sql\nSELECT u.name FROM users u ORDER BY u.id"
k7 = "--sql\nSELECT t.id, t.title FROM teams t JOIN users u ON u.team_id = t.id ORDER BY title, id"
# error: [ambiguous-column] "column reference `id` is ambiguous: `t`, `u` all have it"
k8 = "--sql\nSELECT t.title FROM teams t JOIN users u ON u.team_id = t.id ORDER BY id"

# INSERT, UPDATE and DELETE.
# error: [insert-missing-column] "INSERT into `users` leaves out `name`, which is NOT NULL and has no default"
# error: [unknown-column] "column `nmae` does not exist in `users`"
i1 = "--sql\nINSERT INTO users (id, nmae) VALUES (1, 'x')"
# error: [unknown-table] "table `missing` is not defined in the schema"
i2 = "--sql\nINSERT INTO missing (a) VALUES (1)"
# error: [unknown-column] "column `nope` does not exist in `users`"
i3 = "--sql\nINSERT INTO orders (id, user_id) SELECT id, nope FROM users"
# error: [unknown-column] "column `nmae` does not exist in `users`"
# error: [unknown-column] "column `nope` does not exist in `teams`, `users`"
i4 = "--sql\nUPDATE users SET nmae = 'x', team_id = (SELECT nope FROM teams) WHERE id = 1"
# error: [unknown-column] "column `idd` does not exist in `u`"
i5 = "--sql\nUPDATE users AS u SET name = 'x' WHERE u.idd = 1"
# error: [unknown-column] "column `titel` does not exist in `teams`"
i6 = "--sql\nDELETE FROM teams WHERE titel = 'x'"
i7 = "--sql\nDELETE FROM orders WHERE user_id IN (SELECT id FROM users WHERE team_id = 1)"

# A query's `WHERE` and `JOIN ... ON` are checked as well.
# error: [unknown-column] "column `idd` does not exist in `t`"
# error: [unknown-column] "column `nmae` does not exist in `u`"
w1 = SQL[tuple[int]]("--sql\nSELECT u.id FROM users u JOIN teams t ON t.idd = u.team_id WHERE u.nmae = 'x'")
# error: [unknown-column] "column `nope` does not exist in `t`"
# error: [nullable-write] "`users.name` is NOT NULL, but `t.title` can be NULL"
w2 = "--sql\nUPDATE users u SET name = t.title FROM teams t WHERE t.id = u.team_id AND t.nope"
w3 = "--sql\nDELETE FROM orders o USING users u WHERE u.id = o.user_id AND u.name = 'x'"

# An `INSERT` target may have an alias, and PostgreSQL's `ON CONFLICT DO UPDATE` reads
# the target and `EXCLUDED`, the row that was not inserted.
w4 = SQL[tuple[str]]("--sql\nINSERT INTO users AS u (id, name) VALUES (1, 'a') ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name WHERE u.name <> EXCLUDED.name RETURNING u.name")
# error: [unknown-column] "column `nope` does not exist in `excluded`"
# error: [unknown-column] "column `nmae` does not exist in `users`"
# error: [unknown-column] "column `titel` does not exist in `users`"
w5 = "--sql\nINSERT INTO users (id, name) VALUES (1, 'a') ON CONFLICT (id) DO UPDATE SET titel = EXCLUDED.nope WHERE users.nmae IS NULL"
# error: [ambiguous-column] "column reference `name` is ambiguous: `users`, `excluded` all have it"
w6 = "--sql\nINSERT INTO users (id, name) VALUES (1, 'a') ON CONFLICT (id) DO UPDATE SET name = name || EXCLUDED.name"

# A subquery over the same table as the outer query names the table once.
# error: [unknown-column] "column `nope` does not exist in `users`"
w7 = SQL[tuple[int]]("--sql\nSELECT (SELECT nope FROM users) FROM users")
```

#### Result column aliases in SQLite and MySQL

SQLite reads a result column's alias anywhere, `WHERE` included; MySQL in `GROUP BY`,
`HAVING` and `ORDER BY` expressions, not in `WHERE`. PostgreSQL only reads a bare
alias in `GROUP BY` and `ORDER BY`.

##### SQLite

```toml
[tool.sqlty]
dialect = "sqlite"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```python
# error:
a = "--sql\nSELECT name AS n FROM users WHERE n = 'a' GROUP BY n || 'x' ORDER BY lower(n)"
```

##### MySQL

```toml
[tool.sqlty]
dialect = "mysql"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL);
```

```python

# error: [unknown-column] "column `n` does not exist in `users`"
m1 = "-- sql\nSELECT name AS n FROM users WHERE n = 'a' ORDER BY lower(n)"

# A user variable (`@name`) or a system variable (`@@name`) is not a column
v1 = "-- sql\nSELECT name, @@version FROM users WHERE id = @uid"
```

#### Ambiguous columns and duplicate FROM names

Two FROM items read by one name get one `duplicate-alias`, and no `unknown-column`
for the columns their qualifier reads. `ambiguous-column` points at each FROM item that has the
column, `duplicate-alias` at the first use of the name: the editor shows them as related
information, `sqlty check` as notes under the diagnostic.

```python
from sqlty import SQL

# error: [ambiguous-column] "column reference `id` is ambiguous: `u`, `t` all have it"
a1 = SQL[tuple[int]]("--sql\nSELECT id FROM users u JOIN teams t ON t.id = u.team_id")
# error: [ambiguous-column] "column reference `id` is ambiguous: `u1`, `u2` all have it"
a2 = SQL[tuple[int]]("--sql\nSELECT id FROM users u1 JOIN users u2 ON u1.id = u2.id")

# Tables in different schemas may share a name.
# error: [duplicate-alias] "table name `p` is specified more than once"
d1 = SQL("--sql\nSELECT p.name, p.total FROM users p JOIN orders p ON p.user_id = p.id")
# error: [duplicate-alias] "table name `users` is specified more than once"
d2 = SQL[tuple[int]]("--sql\nSELECT 1 FROM users, users")
# error: [duplicate-alias] "table name `t` is specified more than once"
d3 = SQL[tuple[int]]("--sql\nSELECT 1 FROM users t JOIN (SELECT 1) t ON true")
# error: [duplicate-alias] "table name `users` is specified more than once"
d4 = SQL[tuple[int]]("--sql\nSELECT 1 FROM users JOIN teams users ON true")
# error: [unknown-table] "table `other.users` is not defined in the schema"
d5 = SQL[tuple[int]]("--sql\nSELECT 1 FROM public.users, other.users")
d6 = SQL[tuple[int]]("--sql\nSELECT 1 FROM users u JOIN users v ON u.id = v.id")
# error: [duplicate-alias] "table name `users` is specified more than once"
d7 = SQL[tuple[int]]("--sql\nSELECT 1 FROM teams users JOIN users ON true")

# Each FROM item that has the column, and the first use of the name, are related locations.
# error: [ambiguous-column] "column reference `id` is ambiguous: `users`, `orders` all have it | related[44:49]: column `id` is here | related[55:61]: column `id` is here"
a = SQL[tuple[int]]("--sql\nSELECT id FROM users JOIN orders ON orders.user_id = users.id")
# error: [duplicate-alias] "table name `p` is specified more than once | related[49:50]: `p` is first used here"
b = SQL[tuple[int]]("--sql\nSELECT 1 FROM users p JOIN orders p ON true")
# error: [ambiguous-column] "| related[24:29]: column `id` is here | related[50:56]: column `id` is here"
c = SQL("--sql\nUPDATE users SET name = 'x' FROM orders WHERE id = 1")
```

##### Duplicate FROM names in SQLite

SQLite accepts duplicate names and reads a column from whichever item has it.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

# error:
a = SQL[tuple[str, int]]("--sql\nSELECT p.name, p.user_id FROM users p JOIN orders p ON true")
```

#### Functions, types and syntax

```python
from typing import Annotated, LiteralString
from sqlty import SQL

# error: [unknown-function] "function `frobnicate` is not known to sqlty"
f1 = SQL[tuple[int]]("--sql\nSELECT frobnicate(id) FROM users")
# error: [unknown-type] "type `mood` has no Python type"
f2 = SQL[tuple[str]]("--sql\nSELECT name::mood FROM users")
# error: [unknown-type] "column `users.shape` has type `RASTER`"
f3 = SQL[tuple[str]]("--sql\nSELECT shape FROM users")
# error: [unsupported-syntax] "expression `1 OPERATOR(pg_catalog.+) 1` is not typed"
f4 = SQL[tuple[object]]("--sql\nSELECT 1 OPERATOR(pg_catalog.+) 1")

# A call in `WHERE`, `JOIN ... ON`, `ORDER BY` or a subquery is reported too. A built-in sqlty types, such as `lower`, is not.
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o1 = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE frobnicate(id)")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o2 = SQL[tuple[int]]("--sql\nSELECT u.id FROM users u JOIN orders o ON o.user_id = u.id AND frobnicate(o.id)")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o3 = SQL[tuple[int]]("--sql\nSELECT id FROM users ORDER BY frobnicate(id)")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o4 = SQL[tuple[int]]("--sql\nSELECT id FROM users u WHERE EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.id AND frobnicate(o.id))")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
o5 = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE lower(frobnicate(name)) = 'a'")
o6 = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE lower(name) = 'a' ORDER BY coalesce(team_id, 0)")

def fetch_value[T](query: Annotated[LiteralString, SQL], form: type[T]) -> T | None: ...

# error: [unknown-column] "column `nope` does not exist in `users`"
h1 = fetch_value("SELECT nope FROM users", int)
h2 = fetch_value("SELECT id FROM users", int)

x1 = SQL[tuple[int]]("--sql\nSELECT nope FROM users")  # sqlty: ignore[unknown-column]
x2 = SQL[tuple[int]]("--sql\nSELECT nope FROM missing")  # sqlty: ignore
```

#### MySQL multi-table UPDATE and DELETE

MySQL's `UPDATE` and `DELETE` may join tables, with `JOIN` or a comma, and read all of
them. A `SET` target is a column of the table it names, or of the one table that has it.

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, team_id INTEGER);
CREATE TABLE teams (id INTEGER PRIMARY KEY, title TEXT);
CREATE TABLE orders (id INTEGER, user_id INTEGER, total NUMERIC(10, 2));
```

```python
from sqlty import SQL

a = "-- sql\nUPDATE users u JOIN teams t ON t.id = u.team_id SET t.title = u.name WHERE title IS NULL"
b = "-- sql\nUPDATE users u, teams t SET t.title = u.name WHERE t.id = u.team_id"
c = "-- sql\nDELETE o FROM orders o JOIN users u ON u.id = o.user_id WHERE u.name = 'x'"
d = "-- sql\nDELETE o, u FROM orders o, users u WHERE u.id = o.user_id AND total IS NULL"
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
# error: [unknown-column] "column `nmae` does not exist in `t`"
# error: [unknown-column] "column `titel` does not exist in `u`, `t`"
e = "-- sql\nUPDATE users u JOIN teams t ON t.id = u.team_id SET t.nmae = 'x', titel = 'y'"
# error: [unknown-column] "column `nope` does not exist in `u`"
f = "-- sql\nDELETE o FROM orders o JOIN users u ON u.id = o.user_id WHERE u.nope"
```

### Only one rule enabled

```toml
[tool.sqlty.rules]
unknown-table = "ignore"
unknown-column = "warn"
```

```python
from sqlty import SQL

# error: [unknown-column] "column `nope` does not exist in `users`"
a = SQL[tuple[int]]("--sql\nSELECT nope FROM users")
b = SQL[tuple[int]]("--sql\nSELECT id FROM missing")
```

### Names that resolve are not reported

```toml
[tool.sqlty.rules]
unknown-table = "error"
unknown-column = "error"
ambiguous-column = "error"
unknown-function = "error"
unknown-type = "error"
unsupported-syntax = "error"
```

#### Names that resolve

`ROW(...)` and `(a, b)` build a record, not a call to a function `row`. The built-in
set-returning functions (`generate_series`, `unnest`, the JSON `*_each` and `*_array_elements`
families, and the ones with OUT parameters such as `pg_get_keywords`) have known columns. The
columns of another table function, such as PostGIS's `ST_Dump`, are not read, so a column taken
from one is reported as unsupported, never as an unknown column or table. The catalog models
PostgreSQL's common system relations, so their columns are typed and checked like a table's.
Other `pg_catalog` and `information_schema` relations are not read. In
`make_interval(days => 3)`, `days` names a parameter of the function, not a column; the value
after `=>` is still checked.

```python
import datetime
import decimal
from typing import Any
from sqlty import SQL

# Row constructors
r1 = SQL[tuple[tuple[Any, ...]]]("--sql\nSELECT ROW(id, name) AS r FROM users")
r2 = SQL[tuple[tuple[Any, ...]]]("--sql\nSELECT (id, name) AS r FROM users")

# CTEs
c1 = SQL[tuple[int, str]]("--sql\nWITH c AS (SELECT id, name FROM users) SELECT id, name FROM c")
c2 = SQL[tuple[int, str]]("--sql\nWITH c(a, b) AS (SELECT id, name FROM users) SELECT a, b FROM c")
c3 = SQL[tuple[int]]("--sql\nWITH RECURSIVE r(n) AS (SELECT 1::INTEGER UNION ALL SELECT n + 1 FROM r) SELECT n FROM r")
c4 = SQL[tuple[int]]("--sql\nWITH c AS (SELECT id FROM users) SELECT c.id FROM c")
c5 = SQL[tuple[int]]("--sql\nWITH RECURSIVE r(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM r WHERE n < 5) SELECT n FROM r")

# Aliases
a1 = SQL[tuple[int, str | None]]("--sql\nSELECT u.id, t.title FROM users u JOIN teams t ON t.id = u.team_id")
a2 = SQL[tuple[int]]("--sql\nSELECT users.id FROM users, orders")
a3 = SQL[tuple[int | None]]("--sql\nSELECT o.id FROM users u JOIN orders o ON o.user_id = u.id")

# Subquery and derived columns
d1 = SQL[tuple[int]]("--sql\nSELECT d.x FROM (SELECT id AS x FROM users) d")
d2 = SQL[tuple[int]]("--sql\nSELECT x FROM (SELECT id AS x FROM users) d")
d3 = SQL[tuple[int]]("--sql\nSELECT x FROM (SELECT id FROM users) AS d(x)")
d4 = SQL[tuple[int]]("--sql\nSELECT id FROM (SELECT 1::INTEGER AS id) AS s")

# Table functions
t1 = SQL[tuple[int]]("--sql\nSELECT g FROM generate_series(1, 3) AS g")
t2 = SQL[tuple[int]]("--sql\nSELECT g.n FROM generate_series(1, 3) AS g(n)")
t3 = SQL[tuple[int | None]]("--sql\nSELECT n FROM unnest(ARRAY[1, 2]) AS n")
t4 = SQL[tuple[str | None]]("--sql\nSELECT k.word FROM pg_get_keywords() AS k")
# error: [unknown-function] "table function `st_dump` is not known to sqlty"
# error: [unsupported-syntax] "column `path` may come from table function st_dump, which sqlty does not read the columns of"
t5 = SQL[tuple[list[int]]]("--sql\nSELECT d.path FROM ST_Dump('POINT(0 0)') AS d")
# error: [unsupported-syntax] "column `tgrelid` may come from system catalog pg_trigger, which sqlty does not read the columns of"
t6 = SQL[tuple[int]]("--sql\nSELECT tgrelid FROM pg_trigger")

# System catalogs
s1 = SQL[tuple[str]]("--sql\nSELECT relname FROM pg_class")
s2 = SQL[tuple[str | None]]("--sql\nSELECT table_name FROM information_schema.tables")
s3 = SQL[tuple[int, str]]("--sql\nSELECT c.oid, c.relname FROM pg_catalog.pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace")
# error: [unknown-column] "column `nope` does not exist in `pg_class`"
s4 = SQL[tuple[int]]("--sql\nSELECT nope FROM pg_class")

# LATERAL
l1 = SQL[tuple[int, int]]("--sql\nSELECT u.id, l.n FROM users u, LATERAL (SELECT count(*) AS n FROM orders o WHERE o.user_id = u.id) l")
l2 = SQL[tuple[decimal.Decimal | None]]("--sql\nSELECT l.total FROM users u CROSS JOIN LATERAL (SELECT o.total FROM orders o WHERE o.user_id = u.id) l")

# USING and NATURAL joins
j1 = SQL[tuple[int]]("--sql\nSELECT id FROM users JOIN teams USING (id)")
j2 = SQL[tuple[int]]("--sql\nSELECT id FROM users NATURAL JOIN teams")
j3 = SQL[tuple[int, str, str | None]]("--sql\nSELECT u.id, u.name, t.title FROM users u JOIN teams t USING (id)")

# Correlated subqueries
o1 = SQL[tuple[decimal.Decimal | None]]("--sql\nSELECT (SELECT max(o.total) FROM orders o WHERE o.user_id = u.id) FROM users u")
o2 = SQL[tuple[str]]("--sql\nSELECT (SELECT u.name) FROM users u")

# Quoted identifiers and case folding
q1 = SQL[tuple[str | None]]('--sql\nSELECT "Mixed" FROM users')
q2 = SQL[tuple[int, str]]("--sql\nSELECT U.ID, NAME FROM Users U")
q3 = SQL[tuple[int]]('--sql\nSELECT "id" FROM "users"')
q4 = SQL[tuple[int]]("--sql\nSELECT Users.Id FROM USERS")

# Whole-row references, NULL and placeholders
w1 = SQL[tuple[object]]("--sql\nSELECT u FROM users u")
w2 = SQL[tuple[None, int]]("--sql\nSELECT NULL, 1::INTEGER")
w3 = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE id = $1")

# DML with RETURNING
m1 = SQL[tuple[int, str]]("--sql\nINSERT INTO users (id, name) VALUES (1, 'a') RETURNING id, name")
m2 = SQL[tuple[int]]("--sql\nUPDATE users u SET name = 'a' FROM teams t WHERE t.id = u.team_id RETURNING u.id")
m3 = SQL[tuple[str | None]]("--sql\nUPDATE users u SET name = 'a' FROM teams t WHERE t.id = u.team_id RETURNING t.title")

# Known functions and types
k1 = SQL[tuple[datetime.datetime, datetime.date, int, str]]("--sql\nSELECT now(), current_date, count(*)::INTEGER, coalesce(name, 'x') FROM users GROUP BY name")

# Named arguments
n1 = "--sql\nDELETE FROM users WHERE now() - make_interval(days => 3) > now()"
n2 = "--sql\nUPDATE users SET name = 'a' WHERE now() < now() + make_interval(secs => id)"
# error: [unknown-column] "column `nope` does not exist in `users`"
n3 = "--sql\nDELETE FROM users WHERE now() - make_interval(days => nope) > now()"
```

#### A recursive CTE over VALUES in SQLite

The anchor's `VALUES` list types the CTE's column.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

# error:
q = SQL[tuple[int]]("--sql\nWITH RECURSIVE r(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM r WHERE n < 5) SELECT n FROM r")
```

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

## Functions and types the schema defines

`unknown-function` and `unknown-type` only fire for names the schema does not
define: functions from `CREATE FUNCTION`, and enums, domains and composite types
from `CREATE TYPE` / `CREATE DOMAIN`, are known.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.rules]
unknown-function = "error"
unknown-type = "error"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TYPE mood AS ENUM ('happy', 'sad');
CREATE DOMAIN percent AS INTEGER CHECK (VALUE BETWEEN 0 AND 100);
CREATE TYPE address AS (street TEXT, zip TEXT);
CREATE FUNCTION add_one(x INTEGER) RETURNS INTEGER LANGUAGE sql AS 'SELECT x + 1';
CREATE FUNCTION user_ids() RETURNS SETOF INTEGER LANGUAGE sql AS 'SELECT id FROM users';
CREATE FUNCTION opaque() LANGUAGE sql AS 'SELECT 1';
```

```python
import typing
from sqlty import SQL

# error:
a = SQL[tuple[int | None]]("--sql\nSELECT add_one(id) FROM users")
# error:
b = SQL[tuple[typing.Literal['happy', 'sad']]]("--sql\nSELECT 'happy'::mood")
# error:
c = SQL[tuple[int]]("--sql\nSELECT id::percent FROM users")
# error:
d = SQL[tuple[int | None]]("--sql\nSELECT user_ids()")
# error:
e = SQL[tuple[object]]("--sql\nSELECT ROW('a', 'b')::address")
# error:
f = SQL[tuple[object]]("--sql\nSELECT opaque()")
# error: [unknown-function] "function `frobnicate` is not known to sqlty"
g = SQL[tuple[int]]("--sql\nSELECT frobnicate(id) FROM users")
# error: [unknown-type] "type `shape` has no Python type"
h = SQL[tuple[int]]("--sql\nSELECT id::shape FROM users")
```

## Composite fields

A composite column has no Python type, so selecting it reports
`unknown-type`. A field read from it, `(p).x`, has the field's type and is
not reported.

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
# error: [unknown-type] "column `shapes.p` has type `POINT2`, which has no Python type"
c = SQL[tuple[object]]("--sql\nSELECT p FROM shapes")

# A field of a whole-row reference, `(s).id`, has the column's type. The row
# itself is not reported, like `NULL` and placeholders.
w1 = SQL[tuple[int, int | None]]("--sql\nSELECT (s).id AS id, ((s).p).x AS x FROM shapes s")
w2 = SQL[tuple[object]]("--sql\nSELECT s FROM shapes s")
```
