---
order: 320
group: "names"
severity: "error"
fixable: false
summary: "Query the database rejects for a reason no other rule names"
origin: "SQL"
---

# rejected-query

Default severity: **error**

## What it does

Reports a query the database rejects for a reason no other rule names: a
`CASE`, `COALESCE`, `GREATEST` or `LEAST` whose results have no common type, a
comparison, `IN`, `BETWEEN`, `LIKE`, `= ANY(array)` or arithmetic operator with no operator
for its operand types, a `LIMIT` or `OFFSET` that is not a `bigint`, or
a string literal that is not valid input for the type it is cast to, compared with or written to, a
parameter used where its types have none, a `$n` the query skips below its highest,
a `SELECT *` with no `FROM`, a SQLite hex literal that does not fit 64 bits, `EXTRACT`
in SQLite, in PostgreSQL a column an `INSERT` or `UPDATE` sets twice and a `DISTINCT ON`
whose expressions do not lead the `ORDER BY` and a call of a built-in function whose argument
types fit none of its overloads (`sum(name)` of a `text` column), and in PostgreSQL, MySQL and SQLite a
subquery whose number of columns its place does not take: one for a scalar subquery, the
left side's for `IN`, `= ANY` and a row. In PostgreSQL and SQLite it also reports an
aggregate in `WHERE`, `JOIN ... ON`, `GROUP BY`, `FILTER` or another aggregate, a window
function there or in `HAVING`, a window function such as `row_number` without `OVER`, and an
`OVER w` whose query has no `WINDOW w`, and `VALUES` rows of different lengths. It reports a write to a view the database cannot
write: in PostgreSQL a materialized view, a view that is not automatically updatable or a
view column that is an expression, with no `INSTEAD OF` trigger or `DO INSTEAD` rule for
the statement; in SQLite any view without an `INSTEAD OF` trigger.
In PostgreSQL and SQLite it reports an `ON CONFLICT` target with no unique index on exactly its
columns, and in PostgreSQL an `ON CONFLICT DO UPDATE` with no target.

In PostgreSQL it also reports a constant such as `'name'` or `1.5` in `ORDER BY`, `GROUP BY` or
`DISTINCT ON`, a column in `LIMIT` or `OFFSET`, a set-returning function such as `unnest` in
`WHERE`, `JOIN ... ON`, `HAVING`, `FILTER` or an aggregate, `array_append` and its kin on
elements of another type, and `json_object(... RETURNING integer)`.
In PostgreSQL it reports a row lock (`FOR UPDATE`, `FOR SHARE`) on rows that are not rows of a
table: with `DISTINCT`, `GROUP BY`, `HAVING`, `UNION`, an aggregate, a window or set-returning
function, on the nullable side of an outer join, or `OF` a name that `FROM` does not have.

It also reports what one database rejects though a close one takes it: `RETURNING` in
MySQL, and in MariaDB `UPDATE ... RETURNING`, the `->` and `->>` operators, `CAST(... AS
JSON)`, `LATERAL`, `VALUES ROW(...)` and `JSON_VALUE(... RETURNING type)`; in CockroachDB
`MERGE`, `JSON_TABLE`, `TABLESAMPLE` and `AS OF SYSTEM TIME` below the top-level statement.

In a TypeScript template checked by the ESLint plugin with node-postgres or postgres.js, it
reports a value right after `IN`, which the driver sends as one parameter that PostgreSQL does
not parse there: use `IN ${sql(ids)}` with postgres.js, `= ANY(${ids})` (`<> ALL(${ids})`
for `NOT IN`) with node-postgres.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE events (id INTEGER PRIMARY KEY, day DATE NOT NULL, note TEXT);
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL cannot match CASE types INT and DATE"
q = SQL("--sql\nSELECT CASE WHEN id > 1 THEN 1 ELSE day END FROM events")
# error: [rejected-query] "PostgreSQL cannot match argument types TEXT and INT"
r = SQL("--sql\nSELECT coalesce(note, id) FROM events")
# error: [rejected-query] "PostgreSQL cannot match parameter `x` types INT and DATE"
t = SQL("--sql\nSELECT note FROM events WHERE id = %(x)s OR day = %(x)s")
# error: [rejected-query] "PostgreSQL rejects `SELECT *` with no FROM: it selects no columns"
s = SQL("--sql\nSELECT *")
# error: [rejected-query] "PostgreSQL rejects a query that skips parameter $2"
u = SQL("--sql\nSELECT note FROM events WHERE id = $1 AND day > $3")
# error: [rejected-query] "PostgreSQL has no operator DATE > INT"
v = SQL("--sql\nSELECT note FROM events WHERE day > 5")
# error: [rejected-query] "`'a'` is not valid input for PostgreSQL `integer`"
w = SQL("--sql\nSELECT note FROM events WHERE id = 'a'")
# error: [rejected-query] "`'2026-13-45'` is not valid input for PostgreSQL `date`"
x = SQL("--sql\nSELECT note FROM events WHERE day IN ('2026-01-01', '2026-13-45')")
# error: [rejected-query] "`'soon'` is not valid input for PostgreSQL `date`"
y = SQL("--sql\nINSERT INTO events (id, day) VALUES (1, 'soon')")
# error: [rejected-query] "`'{a}'` is not valid input for PostgreSQL `jsonb`"
j = SQL("--sql\nSELECT '{a}'::jsonb AS document")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
z = SQL("--sql\nSELECT note FROM events WHERE count(*) > 1")
# error: [rejected-query] "PostgreSQL rejects a constant in ORDER BY"
k = SQL("--sql\nSELECT note FROM events ORDER BY 'day'")
# error: [rejected-query] "PostgreSQL rejects column `id` in LIMIT"
c = SQL("--sql\nSELECT note FROM events LIMIT id")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in WHERE"
f = SQL("--sql\nSELECT note FROM events WHERE generate_series(1, 2) = id")
# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (day)`: `events` has no unique index on exactly these columns"
e = SQL("--sql\nINSERT INTO events (id, day) VALUES (1, '2026-01-01') ON CONFLICT (day) DO NOTHING")
```

A string literal or a parameter takes the type of the other results, so it
always matches:

```python
import datetime

from sqlty import SQL

# error:
q = SQL[tuple[datetime.date]]("--sql\nSELECT coalesce(day, '2024-01-01') FROM events")
r = SQL[tuple[str | None]]("--sql\nSELECT CASE WHEN id > %s THEN note ELSE %s END FROM events")
```

psycopg sends a `UUID`, a `date` or a number with its PostgreSQL type, so where the call
passes one, a cast converts the parameter instead of typing it for its other uses:

```python
import datetime

import psycopg


def find(conn: psycopg.Connection, day: datetime.date, text: str) -> None:
    # error:
    conn.execute("SELECT note FROM events WHERE note = %(x)s::text OR day = %(x)s", {"x": day})
    # error: [rejected-query] "PostgreSQL cannot match parameter `x` types TEXT and DATE"
    conn.execute("SELECT note FROM events WHERE note = %(x)s::text OR day = %(x)s", {"x": text})
```

## Why is this bad?

PostgreSQL rejects the query: `CASE types integer and date cannot be matched`,
`operator does not exist: date = integer`, `invalid input syntax for type date: "soon"`, `could not determine data type of parameter
$2`, `SELECT * with no tables specified is not valid`, `aggregate functions are not allowed in WHERE`,
`there is no unique or exclusion constraint matching the ON CONFLICT specification`. SQLite says `no tables specified`,
`hex literal too big` and, for `EXTRACT`, `near "FROM": syntax error`. MySQL `No tables
used`, DuckDB `* expression without FROM clause` and, for a skipped `$n`, `Parameter
argument/count mismatch`. The column has no type to infer.

## How to fix

Cast the results or operands to one type (`day::text`), pass a parameter for each type, number the
parameters from `$1` without gaps, select the columns by name, or spell the number in
decimal. In SQLite, read a date part with `strftime`: `strftime('%Y', day)`. Filter on an
aggregate in `HAVING`, on a window function in an outer query, and add `OVER (...)` to a window
function. Sort by the column, not its quoted name, and call a set-returning function in `FROM`
or in the select list of a subquery.
Lock the rows in a subquery or a CTE and aggregate outside it; under an outer join, name the
table to lock with `OF`.
Write a view through its base table, or give it an `INSTEAD OF` trigger for the statement.
Name the columns of a primary key, unique constraint or unique index in `ON CONFLICT`, and repeat
the `WHERE` of a partial index.

## Configuration

An error by default: the database rejects such SQL. Lower or turn it off:

```toml
[tool.sqlty.rules]
rejected-query = "warn"
```

Needs no schema, except for the values `INSERT` and `UPDATE` write, `ON CONFLICT` targets and writes to views, judged
in the `postgres` and `sqlite` dialects. Results of different types
are judged in the `postgres` dialect, by PostgreSQL's type categories: numbers, strings, dates
and times, booleans and intervals. Operators are judged in the `postgres` dialect too, for
numbers, strings, booleans, dates, times, UUIDs, JSON and arrays; arithmetic with a date, a
time, an interval or JSON is not judged, nor is a string literal in an `IN` list that also
holds other values. String
literals are judged in the `postgres` dialect, unless they hold a `%s` or `%(name)s` the driver
may fill in. MySQL and SQLite convert operands, so they report no operator. `SELECT *` with no `FROM` is judged in the
`postgres`, `mysql`, `sqlite` and `duckdb` dialects; ClickHouse reads its
`system.one` table. Skipped parameters are judged in the `postgres` and `duckdb` dialects:
sqlite3 binds `NULL` to a skipped `?n`. Aggregate and window functions are judged in the
`postgres` and `sqlite` dialects. An aggregate in a subquery that reads only outer columns
belongs to the query those columns come from: PostgreSQL rejects it where that query holds the
subquery in `WHERE`, `JOIN ... ON` or `GROUP BY`. SQLite does too, and also rejects it in the
`WHERE` of a subquery with no `GROUP BY` and no aggregate in its select list. In the `sqlite`
dialect it is not judged in a subquery's select list, which SQLite drops under `EXISTS`, nor in
the `HAVING` of a subquery that reads a view, a CTE or a derived table, which some versions accept. One whose columns can't be placed, for want of a schema, is not judged.
PostgreSQL also judges the windows a `WINDOW`
definition names; SQLite only those a call uses.
