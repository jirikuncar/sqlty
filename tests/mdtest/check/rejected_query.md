# rejected-query

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE t (i INT, d DATE, ts TIMESTAMPTZ, b BOOLEAN NOT NULL, tx TEXT, n NUMERIC, iv INTERVAL, tm TIME);
```

## Results of different type categories

Numbers, dates and timestamps promote; a string literal, `NULL` and a parameter
take the type of the other results. `SELECT *` with no `FROM` selects no columns.

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL cannot match CASE types TEXT and INT"
a = SQL("--sql\nSELECT CASE WHEN b THEN tx ELSE i END FROM t")
# error: [rejected-query] "PostgreSQL cannot match CASE types BOOLEAN and INT"
b = SQL("--sql\nSELECT CASE WHEN b THEN true ELSE 1 END FROM t")
# error: [rejected-query] "PostgreSQL cannot match CASE types INTERVAL and TIME"
c = SQL("--sql\nSELECT CASE WHEN b THEN iv ELSE tm END FROM t")
# error: [rejected-query] "PostgreSQL cannot match argument types INT and DATE"
d = SQL("--sql\nSELECT coalesce(i, d) FROM t")

# The types promote.
f = SQL("--sql\nSELECT greatest(i, n), coalesce(d, ts), coalesce(d, '2020-01-01') FROM t")
g = SQL("--sql\nSELECT coalesce(i, $1), CASE WHEN b THEN NULL ELSE d END FROM t")
```

## JSON and UUID match no other category

`json`, `jsonb` and `uuid` are user-defined types (category `U`) to PostgreSQL,
which never match a string or a number: `COALESCE types jsonb and text cannot
be matched`. `json` and `jsonb` cast to each other, and a string literal or a
parameter takes their type.

`schema.sql`:

```sql
CREATE TABLE d (j JSONB, js JSON, u UUID, tx TEXT, i INT, b BOOLEAN NOT NULL);
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL cannot match argument types JSONB and TEXT"
v1 = SQL("--sql\nSELECT coalesce(j, tx) FROM d")
# error: [rejected-query] "PostgreSQL cannot match argument types UUID and TEXT"
v2 = SQL("--sql\nSELECT coalesce(u, tx) FROM d")
# error: [rejected-query] "PostgreSQL cannot match CASE types JSONB and TEXT"
v3 = SQL("--sql\nSELECT CASE WHEN b THEN j ELSE tx END FROM d")
# error: [rejected-query] "PostgreSQL cannot match argument types UUID and JSONB"
v4 = SQL("--sql\nSELECT coalesce(u, j) FROM d")
# error: [rejected-query] "PostgreSQL cannot match argument types JSON and INT"
v5 = SQL("--sql\nSELECT coalesce(js, i) FROM d")

v6 = SQL("--sql\nSELECT coalesce(j, js), coalesce(u, 'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11'), coalesce(j, '{}'), coalesce(u, $1) FROM d")
```

A rejected expression has no type:

```sql
SELECT coalesce(j, tx) AS a, CASE WHEN b THEN u ELSE tx END AS c FROM d
-- columns: a: None (None)
-- columns: c: None (None)
```

## Operators with no operator for their operand types

A comparison, `IN`, `BETWEEN` or arithmetic operator needs an operator for its operand
types: PostgreSQL never converts a number to a string, a boolean or a date. An untyped string
literal takes the other operand's type, so it must be valid input for it.

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL, born DATE, active BOOLEAN NOT NULL, tags TEXT[], u UUID, n NUMERIC, tm TIME, iv INTERVAL);
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL has no operator INT = TEXT"
a = SQL("--sql\nSELECT id FROM users WHERE id = name")
# error: [rejected-query] "PostgreSQL has no operator DATE > INT"
b = SQL("--sql\nSELECT id FROM users WHERE born > 5")
# error: [rejected-query] "PostgreSQL has no operator BOOLEAN = INT"
c = SQL("--sql\nSELECT id FROM users WHERE active = 1")
# error: [rejected-query] "PostgreSQL has no operator TEXT = INT"
d = SQL("--sql\nSELECT id FROM users WHERE name = 5")
# error: [rejected-query] "PostgreSQL has no operator ARRAY<TEXT> = TEXT"
e = SQL("--sql\nSELECT id FROM users WHERE tags = name")
# error: [rejected-query] "`'a'` is not valid input for PostgreSQL `integer`"
# error: [rejected-query] "`'b'` is not valid input for PostgreSQL `integer`"
f = SQL("--sql\nSELECT id FROM users WHERE id IN ('a', 'b')")
# error: [rejected-query] "PostgreSQL has no operator INT + TEXT"
g = SQL("--sql\nSELECT id + name AS x FROM users")
# error: [rejected-query] "PostgreSQL has no operator INT <= TEXT"
h = SQL("--sql\nSELECT id FROM users WHERE id BETWEEN 1 AND name")
# error: [rejected-query] "PostgreSQL has no operator INT = TEXT"
i = SQL("--sql\nSELECT u1.id FROM users u1 JOIN users u2 ON u1.id = u2.name")
# error: [rejected-query] "`'abc'` is not valid input for PostgreSQL `uuid`"
# error: [rejected-query] "`'maybe'` is not valid input for PostgreSQL `boolean`"
# error: [rejected-query] "`'x'` is not valid input for PostgreSQL `numeric`"
j = SQL("--sql\nSELECT id FROM users WHERE u = 'abc' OR active = 'maybe' OR n = 'x'")
# error: [rejected-query] "PostgreSQL has no operator DATE < INTERVAL"
# error: [rejected-query] "PostgreSQL has no operator DATE = TIME"
l = SQL("--sql\nSELECT id FROM users WHERE born = tm OR born < iv")
# error: [rejected-query] "PostgreSQL has no operator TEXT - TEXT"
k = SQL("--sql\nSELECT name || name AS x, active AND true AS y FROM users WHERE name - name = 'a'")
```

A literal beside an expression that holds a placeholder is not judged, since the parameter may
change the type PostgreSQL gives it:

```sql
SELECT id + $1 + 'x' AS a FROM users
-- columns: a: int (INT)
```

`LIKE` and `ILIKE` take strings on both sides, even an untyped string literal on the left;
`= ANY(array)` and `= ALL(array)` compare with the array's element type; `LIMIT`, `OFFSET` and
`FETCH FIRST` take a `bigint`, so a string literal must be valid `bigint` input:

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL has no operator TEXT LIKE INT"
a = SQL("--sql\nSELECT id FROM users WHERE name LIKE 5 OR name NOT LIKE 5")
# error: [rejected-query] "PostgreSQL has no operator INT LIKE TEXT"
b = SQL("--sql\nSELECT id FROM users WHERE id LIKE 'a%'")
# error: [rejected-query] "PostgreSQL has no operator DATE ILIKE TEXT"
c = SQL("--sql\nSELECT id FROM users WHERE born ILIKE name")
# error: [rejected-query] "PostgreSQL has no operator INT = TEXT"
d = SQL("--sql\nSELECT id FROM users WHERE id = ANY(ARRAY['a']) OR id = ALL(tags)")
# error: [rejected-query] "`'a'` is not valid input for PostgreSQL `bigint`"
e = SQL("--sql\nSELECT id FROM users LIMIT 'a' OFFSET 'a'")
# error: [rejected-query] "PostgreSQL takes a bigint for LIMIT, not TEXT"
f = SQL("--sql\nSELECT id FROM users LIMIT (SELECT name FROM users LIMIT 1)")
# error: [rejected-query] "PostgreSQL takes a bigint for OFFSET, not DATE"
g = SQL("--sql\nSELECT id FROM users OFFSET (SELECT born FROM users LIMIT 1)")
h = SQL("--sql\nSELECT id FROM users WHERE name LIKE 'a%' AND 'a' ILIKE name AND name LIKE %s")
i = SQL("--sql\nSELECT id FROM users WHERE name = ANY('{a,b}') AND id = ANY(ARRAY[1, 2]) AND n = ANY(ARRAY[1.5])")
j = SQL("--sql\nSELECT id FROM users LIMIT '5' OFFSET 1.5")
k = SQL("--sql\nSELECT id FROM users WHERE name LIKE ANY(ARRAY['a', 'b'])")
l = SQL("--sql\nSELECT id FROM users WHERE name::bytea LIKE 'a%' AND 'a' NOT LIKE name::bytea AND name::bytea LIKE name::bytea")
# error: [rejected-query] "PostgreSQL has no operator VARBINARY LIKE TEXT"
m = SQL("--sql\nSELECT id FROM users WHERE name::bytea LIKE name")
# error: [rejected-query] "PostgreSQL has no operator VARBINARY ILIKE TEXT"
n = SQL("--sql\nSELECT id FROM users WHERE name::bytea ILIKE 'a%'")
# error:
```

Dates, times and intervals are checked against PostgreSQL's input syntax, its special values
such as `'infinity'` and `'today'` accepted, and so are both bounds of `BETWEEN` and the values
written by `INSERT ... VALUES` and `UPDATE ... SET`:

```python
from sqlty import SQL

# error: [rejected-query] "`'2026-13-45'` is not valid input for PostgreSQL `date`"
# error: [rejected-query] "`'yesterday-ish'` is not valid input for PostgreSQL `date`"
a = SQL("--sql\nSELECT id FROM users WHERE born = '2026-13-45' OR born = 'yesterday-ish'")
# error: [rejected-query] "`'25:00'` is not valid input for PostgreSQL `time`"
# error: [rejected-query] "`'forever'` is not valid input for PostgreSQL `interval`"
b = SQL("--sql\nSELECT id FROM users WHERE tm < '25:00' OR iv > 'forever'")
# error: [rejected-query] "`'x'` is not valid input for PostgreSQL `date`"
c = SQL("--sql\nSELECT id FROM users WHERE born BETWEEN '2020-01-01' AND 'x'")
# error: [rejected-query] "`'a'` is not valid input for PostgreSQL `integer`"
# error: [rejected-query] "`'maybe'` is not valid input for PostgreSQL `boolean`"
d = SQL("--sql\nINSERT INTO users (id, name, active) VALUES ('a', 'x', 'maybe'), (1, 'y', true)")
# error: [rejected-query] "`'x'` is not valid input for PostgreSQL `date`"
e = SQL("--sql\nUPDATE users SET born = 'x' WHERE id = 1")
```

A time or a lone number is not a date: PostgreSQL needs a year, a month and a day.

```python
from sqlty import SQL

# error: [rejected-query] "`'12:30'` is not valid input for PostgreSQL `date`"
# error: [rejected-query] "`'1.5'` is not valid input for PostgreSQL `date`"
a = SQL("--sql\nSELECT id FROM users WHERE born = '12:30' OR born = '1.5'")
# error: [rejected-query] "`'12:30'` is not valid input for PostgreSQL `date`"
b = SQL("--sql\nSELECT id FROM users WHERE born IN ('12:30')")
# error: [rejected-query] "`'12'` is not valid input for PostgreSQL `date`"
c = SQL("--sql\nINSERT INTO users (id, name, active, born) VALUES (1, 'x', true, '12')")
# error: [rejected-query] "`'2026'` is not valid input for PostgreSQL `date`"
d = SQL("--sql\nUPDATE users SET born = '2026' WHERE id = 1")
```

Special values and valid text are accepted, and so is arithmetic with a date, time or
interval, where a string literal can be an interval. An `IN` list that mixes strings with
numbers takes their common type, and so does a multi-row `VALUES` with `ORDER BY`, `LIMIT` or
`WITH`, so their strings are not checked against the column:

```python
from sqlty import SQL

a = SQL("--sql\nSELECT id FROM users WHERE born IN ('infinity', '-infinity', 'epoch', 'today utc', '2024-02-29')")
b = SQL("--sql\nSELECT id FROM users WHERE tm = 'allballs' AND iv = '1 day' AND id IN ('1', 1.5)")
c = SQL("--sql\nINSERT INTO users (id, name, active) VALUES ('1.5', 'x', 'yes'), (1.5, 'y', 'no') LIMIT 2")
d = SQL("--sql\nUPDATE users SET born = 'today', id = '2' WHERE id = 1")
e = SQL("--sql\nSELECT id FROM users WHERE born - '2020-01-01' > 0 AND tm + '.' > tm AND iv + '2 hours' > iv")
f = SQL("--sql\nSELECT id FROM users WHERE born IN ('20261204', '2026-12-04 10:00', 'J2451187', '1999.008')")
# error:
```

Numbers promote, dates and timestamps compare, `time` casts to `interval`, a date plus an
integer is a date, the items of an `IN` list share one type, and a parameter or `NULL` takes
the type of the other operand:

```python
from sqlty import SQL

a = SQL("--sql\nSELECT id FROM users WHERE id = n AND id = '0x1F' AND born > '2020-01-01' AND tm = iv")
b = SQL("--sql\nSELECT born + 1 AS a, born - born AS b, id * 2.5 AS c FROM users")
c = SQL("--sql\nSELECT id FROM users WHERE active = 'yes' AND u = '{a0eebc999c0b4ef8bb6d6bb9bd380a11}'")
d = SQL("--sql\nSELECT id FROM users WHERE id = %s AND born = %s OR %s > born OR NULL > id")
e = SQL("--sql\nSELECT id FROM users WHERE tags = '{a}' AND id IN (1.5, '2.5') AND n BETWEEN 1 AND '2.5'")
# error:
```


## Binary strings, amounts and arrays meet only their own kind

`schema.sql`:

```sql
CREATE TABLE paid (id INT NOT NULL, tx TEXT NOT NULL, raw BYTEA NOT NULL, price MONEY NOT NULL, tags TEXT[] NOT NULL);
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL has no operator VARBINARY = TEXT"
a = SQL("--sql\nSELECT id FROM paid WHERE raw = tx")
# error: [rejected-query] "PostgreSQL has no operator MONEY > INT"
b = SQL("--sql\nSELECT id FROM paid WHERE price > id")
# error: [rejected-query] "PostgreSQL has no operator MONEY + INT"
c = SQL("--sql\nSELECT price + id AS total FROM paid")
# error: [rejected-query] "PostgreSQL cannot match argument types ARRAY and TEXT"
d = SQL("--sql\nSELECT coalesce(tags, tx) AS tag FROM paid")

ok = SQL("--sql\nSELECT price * id AS a, price + price AS b, coalesce(raw, 'x') AS c, raw = 'x' AS d FROM paid WHERE price > '1'")
```

## Columns set twice and `DISTINCT ON` against `ORDER BY`

PostgreSQL rejects a column named twice in an `INSERT` column list, `column "i" specified more
than once`, or set twice by `UPDATE` or `ON CONFLICT DO UPDATE`, `multiple assignments to same
column "i"`. A field of a composite column is not the column, so `p.a` and `q.a` are two
targets.

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects column `i` set more than once | related[32:33]: `i` is first set here"
a = SQL("--sql\nINSERT INTO t (i, i, b, i) VALUES (1, 2, true, 3)")
# error: [rejected-query] "PostgreSQL rejects column `i` set more than once"
b = SQL("--sql\nUPDATE t SET i = i, i = 2 WHERE i = 1")
# error: [rejected-query] "PostgreSQL rejects column `tx` set more than once"
c = SQL("--sql\nUPDATE t SET (tx, i) = ('a', 1), tx = 'b' WHERE i = 1")
# error: [rejected-query] "PostgreSQL rejects column `tx` set more than once"
d = SQL("--sql\nINSERT INTO t (i, b) VALUES (1, true) ON CONFLICT ON CONSTRAINT t_i DO UPDATE SET tx = 'a', tx = 'b'")
```

`SELECT DISTINCT ON (...)` with an `ORDER BY` must start the `ORDER BY` with the `DISTINCT ON`
expressions, in any order: `SELECT DISTINCT ON expressions must match initial ORDER BY
expressions`. A key is matched by the output column or alias it names, or by its position;
an expression other than a column is not compared, so a query with one is not judged:

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects `DISTINCT ON` expressions that are not the leading `ORDER BY` expressions"
a = SQL("--sql\nSELECT DISTINCT ON (tx) i FROM t ORDER BY i")
# error: [rejected-query] "PostgreSQL rejects `DISTINCT ON` expressions that are not the leading `ORDER BY` expressions"
b = SQL("--sql\nSELECT DISTINCT ON (tx, i) i FROM t ORDER BY i, d, tx")
# error: [rejected-query] "PostgreSQL rejects `DISTINCT ON` expressions that are not the leading `ORDER BY` expressions"
c = SQL("--sql\nSELECT DISTINCT ON (2) i, tx FROM t ORDER BY i")
c2 = SQL("--sql\nSELECT DISTINCT ON (tx) i FROM t ORDER BY tx DESC, i")
c3 = SQL("--sql\nSELECT DISTINCT ON (tx, i) i FROM t ORDER BY i")
c4 = SQL("--sql\nSELECT DISTINCT ON (x) i AS x FROM t AS u ORDER BY u.i, 1")
c5 = SQL("--sql\nSELECT DISTINCT ON (lower(tx)) i FROM t ORDER BY lower(tx), i")
c6 = SQL("--sql\nSELECT DISTINCT ON (tx) i FROM t")
c7 = SQL("--sql\nSELECT DISTINCT ON (t.d) *, i FROM t ORDER BY 2")
# error:
```

## Aggregate and window functions where SQL forbids them

PostgreSQL computes aggregates after `WHERE`, `JOIN ... ON` and `GROUP BY`, and window functions
after `HAVING`, so it rejects them there: `aggregate functions are not allowed in WHERE`. An
aggregate takes neither in its arguments or `FILTER`, and `row_number`, `rank`, `lag` and the
other window functions need `OVER`. A subquery is its own query, but an aggregate of outer
columns only belongs to the outer query, and is judged by where that one holds the subquery.
`rank(1) WITHIN GROUP (...)` is an aggregate.

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
a = SQL("--sql\nSELECT i FROM t WHERE count(*) > 1")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in JOIN conditions"
b = SQL("--sql\nSELECT t.i FROM t JOIN t AS u ON u.i = t.i AND max(u.i) = 1")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in GROUP BY"
c = SQL("--sql\nSELECT count(*) FROM t GROUP BY tx || max(i)")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in aggregate arguments"
d = SQL("--sql\nSELECT max(coalesce(count(*), 0)) FROM t")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in FILTER"
e = SQL("--sql\nSELECT sum(i) FILTER (WHERE count(*) > 1) FROM t")
# error: [rejected-query] "PostgreSQL rejects window function `row_number` without OVER"
f = SQL("--sql\nSELECT row_number() FROM t")
# error: [rejected-query] "PostgreSQL rejects window functions in WHERE"
g = SQL("--sql\nSELECT i FROM t WHERE lag(i) OVER () > 1")
# error: [rejected-query] "PostgreSQL rejects window functions in HAVING"
h = SQL("--sql\nSELECT tx FROM t GROUP BY tx HAVING count(*) OVER () > 1")
# error: [rejected-query] "PostgreSQL rejects window functions in aggregate arguments"
k = SQL("--sql\nSELECT sum(rank() OVER (ORDER BY i)) FROM t")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in GROUP BY"
l = SQL("--sql\nSELECT count(*) AS c FROM t GROUP BY c")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
m = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT 1 FROM t WHERE count(t.i + o.i) > 1)")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
o1 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT 1 FROM t AS u WHERE u.i = max(o.i))")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
o2 = SQL("--sql\nSELECT i FROM t AS o WHERE i IN (SELECT max(u.i) FROM t AS u GROUP BY u.tx HAVING count(o.i) > 0)")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
o3 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT 1 FROM t WHERE count((SELECT o.i)) > 1)")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
o4 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT 1 FROM t AS u WHERE EXISTS (SELECT 1 FROM t AS w WHERE w.i = max(o.i)))")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in JOIN conditions"
o5 = SQL("--sql\nSELECT o.i FROM t AS o JOIN t AS p ON p.i = o.i AND EXISTS (SELECT 1 FROM t AS u WHERE u.i = max(o.i))")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
o6 = SQL("--sql\nSELECT i FROM t AS o WHERE i = (SELECT u.i FROM t AS u GROUP BY u.i HAVING count(o.i) > 0) ORDER BY (SELECT u.i FROM t AS u GROUP BY u.i HAVING count(o.i) > 0)")

n1 = SQL("--sql\nSELECT tx, count(*), sum(count(*)) OVER (), rank() OVER (ORDER BY max(i)) FROM t GROUP BY tx HAVING count(*) > 1")
n2 = SQL("--sql\nSELECT tx FROM t GROUP BY tx HAVING EXISTS (SELECT 1 FROM t AS u WHERE u.i = max(t.i))")
n3 = SQL("--sql\nSELECT rank(1) WITHIN GROUP (ORDER BY i), greatest(i, 1) FROM t WHERE greatest(i, 1) > 0 GROUP BY i")
n4 = SQL("--sql\nSELECT i FROM t WHERE i IN (SELECT max(i) FROM t) ORDER BY row_number() OVER ()")
n5 = SQL("--sql\nSELECT (SELECT u.i FROM t AS u WHERE u.i = max(o.i) LIMIT 1) FROM t AS o")
n6 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT 1 FROM t AS u GROUP BY u.tx HAVING EXISTS (SELECT 1 FROM t AS w WHERE w.i = max(u.i)))")
# error:
```

## Windows no `WINDOW` clause defines

`OVER w` and `OVER (w ...)` name a window of the query's own `WINDOW` clause: `window "w" does
not exist`. A subquery is its own query, so it does not see the outer `WINDOW`. PostgreSQL also
resolves the windows and columns a `WINDOW` definition names, even when no call uses it.

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects window `w`, which no WINDOW clause defines"
a = SQL("--sql\nSELECT sum(i) OVER w FROM t")
# error: [rejected-query] "PostgreSQL rejects window `v`, which no WINDOW clause defines"
b = SQL("--sql\nSELECT sum(i) OVER (v ORDER BY i) FROM t WINDOW w AS (PARTITION BY tx)")
# error: [rejected-query] "PostgreSQL rejects window `w`, which no WINDOW clause defines"
c = SQL("--sql\nSELECT i FROM t WINDOW v AS (w ORDER BY i)")
# error: [rejected-query] "PostgreSQL rejects window `w`, which no WINDOW clause defines"
d = SQL("--sql\nSELECT i FROM t ORDER BY sum(i) OVER w")
# error: [rejected-query] "PostgreSQL rejects window `w`, which no WINDOW clause defines"
e = SQL("--sql\nSELECT (SELECT sum(i) OVER w FROM t LIMIT 1) FROM t WINDOW w AS (ORDER BY i)")
# error: [unknown-column] "column `nope` does not exist in `t`"
f = SQL("--sql\nSELECT i FROM t WINDOW w AS (PARTITION BY nope)")

g = SQL("--sql\nSELECT sum(i) OVER W, sum(i) OVER (w ORDER BY i) FROM t WINDOW w AS (PARTITION BY tx), v AS (w ORDER BY d)")
# error:
```

## Subqueries with the wrong number of columns

A scalar subquery returns one column; `IN`, `= ANY` and `= ALL` over a subquery, and a row
compared with one, take as many columns as their left side:

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects a subquery of 2 columns where 1 is expected"
a = SQL("--sql\nSELECT (SELECT i, tx FROM t LIMIT 1) AS a")
# error: [rejected-query] "PostgreSQL rejects a subquery of 2 columns where 1 is expected"
b = SQL("--sql\nSELECT i FROM t WHERE i IN (SELECT i, tx FROM t)")
# error: [rejected-query] "PostgreSQL rejects a subquery of 8 columns where 1 is expected"
c = SQL("--sql\nSELECT i FROM t WHERE i = ANY (SELECT * FROM t)")
# error: [rejected-query] "PostgreSQL rejects a subquery of 1 column where 2 are expected"
d = SQL("--sql\nSELECT i FROM t WHERE (i, tx) = (SELECT i FROM t LIMIT 1)")
# error: [rejected-query] "PostgreSQL rejects a subquery of 3 columns where 2 are expected"
e = SQL("--sql\nSELECT i FROM t WHERE (i, tx) NOT IN (SELECT i, tx, b FROM t)")
# error: [rejected-query] "PostgreSQL rejects a subquery of 1 column where 2 are expected"
h = SQL("--sql\nUPDATE t SET (i, tx) = (SELECT i FROM t LIMIT 1) WHERE i = 1")
f = SQL("--sql\nSELECT i FROM t WHERE (i, tx) IN (SELECT i, tx FROM t) AND EXISTS (SELECT i, tx FROM t)")
j = SQL("--sql\nSELECT i FROM t WHERE ROW(i, tx) = (SELECT i, tx FROM t LIMIT 1)")
k = SQL("--sql\nUPDATE t SET (i, tx) = (SELECT i, tx FROM t LIMIT 1) WHERE i = 1")
g = SQL("--sql\nSELECT i FROM t WHERE i = ALL (SELECT i FROM t UNION SELECT i FROM t)")
```

## Numbered parameters that skip a number

PostgreSQL cannot type a `$n` the query does not use, so a gap below the highest
`$n` is rejected: `could not determine data type of parameter $2`.

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects a query that skips parameter $2"
a = SQL("--sql\nSELECT i FROM t WHERE tx = $1 AND i > $3")
# error: [rejected-query] "PostgreSQL rejects a query that skips parameters $1, $3-$5"
b = SQL("--sql\nSELECT $2::int, $6::int, $2::int")
c = SQL("--sql\nSELECT $2::int, $1::int")
```

A `$n` in a function body is the function's argument, and `PREPARE` declares its parameters.
A query that mixes `%s` with `$n` is not judged:

```python
from sqlty import SQL

# error:
a = SQL("--sql\nCREATE FUNCTION f(a int, b int) RETURNS int LANGUAGE sql RETURN $2")
b = SQL("--sql\nPREPARE p(int, int) AS SELECT $2")
c = SQL("--sql\nSELECT %s::int, $3::int")
d = SQL("--sql\nSELECT $$%s$$, %s::int")
```

## SQLite

Only PostgreSQL judges the types of results: SQLite converts them. `SELECT *` with no `FROM`
selects no columns. A hex literal is a 64-bit integer, in two's complement. sqlite3 binds
`NULL` to a `?n` the query skips.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

a = SQL("--sql\nSELECT CASE WHEN b THEN tx ELSE i END, i = tx, i + 'a' FROM t WHERE i = 'a'")
# error: [rejected-query] "SQLite rejects `SELECT *` with no FROM: it selects no columns"
b = SQL("--sql\nSELECT *")
# error: [rejected-query] "hex literal too big: 0x1FFFFFFFFFFFFFFFF"
c = SQL("--sql\nSELECT 0x1FFFFFFFFFFFFFFFF")
d = SQL[tuple[int, bytes]]("--sql\nSELECT 0xFFFFFFFFFFFFFFFF, X'AB'")
e = SQL("--sql\nSELECT ?1, ?3")
l = SQL("--sql\nSELECT i FROM t WHERE i LIKE 5 LIMIT 'a'")
f = SQL("--sql\nINSERT INTO t (i, i, b) VALUES (1, 2, true)")
g = SQL("--sql\nUPDATE t SET i = 1, i = 2 WHERE i = 1")
# error: [rejected-query] "SQLite rejects a subquery of 2 columns where 1 is expected"
s1 = SQL("--sql\nSELECT i FROM t WHERE i IN (SELECT i, tx FROM t)")
# error: [rejected-query] "SQLite rejects a subquery of 1 column where 2 are expected"
s2 = SQL("--sql\nSELECT i FROM t WHERE (SELECT i FROM t LIMIT 1) = (i, tx)")
s3 = SQL("--sql\nSELECT i FROM t WHERE (SELECT i, tx FROM t LIMIT 1) IN (SELECT i, tx FROM t) AND (i, tx) IS (SELECT i, tx FROM t)")
```

SQLite rejects an aggregate or window function where PostgreSQL does: `misuse of aggregate
function count()`. Its `max(a, b)` is a scalar function.

```python
from sqlty import SQL

# error: [rejected-query] "SQLite rejects aggregate functions in WHERE"
m1 = SQL("--sql\nSELECT i FROM t WHERE count(*) > 1")
# error: [rejected-query] "SQLite rejects window function `ntile` without OVER"
m2 = SQL("--sql\nSELECT ntile(2) FROM t")
# error: [rejected-query] "SQLite rejects window functions in GROUP BY"
m3 = SQL("--sql\nSELECT count(*) FROM t GROUP BY row_number() OVER ()")
# error: [rejected-query] "SQLite rejects aggregate functions in WHERE"
m4 = SQL("--sql\nSELECT i FROM t WHERE json_group_array(i) IS NOT NULL")
# error: [rejected-query] "SQLite rejects aggregate functions in WHERE"
o1 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT 1 FROM t AS u WHERE u.i = max(o.i))")
# error: [rejected-query] "SQLite rejects aggregate functions in WHERE"
o2 = SQL("--sql\nSELECT o.tx FROM t AS o GROUP BY o.tx HAVING EXISTS (SELECT 1 FROM t AS u WHERE u.i = max(o.i))")
o3 = SQL("--sql\nSELECT (SELECT max(o.i) FROM t AS u LIMIT 1) FROM t AS o")
o4 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT max(o.i) FROM t AS u)")
o5 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT (SELECT 1 FROM t AS w GROUP BY w.i HAVING count(o.i) > 1) FROM t AS u)")
o6 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT 1 FROM t AS u ORDER BY (SELECT 1 FROM t AS w GROUP BY w.i HAVING count(o.i) > 1))")
o8 = SQL("--sql\nSELECT o.i, (SELECT count(*) FROM t AS u WHERE u.i < max(o.i)) AS n FROM t AS o GROUP BY o.i")
o9 = SQL("--sql\nSELECT o.i FROM t AS o GROUP BY o.i HAVING EXISTS (SELECT 1 FROM t AS u WHERE u.i = max(o.i) GROUP BY u.i)")
# error: [rejected-query] "SQLite rejects aggregate functions in WHERE"
o10 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT count(*) FROM t AS u WHERE u.i = max(o.i))")
o11 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (SELECT 1 FROM (SELECT i FROM t) AS u GROUP BY u.i HAVING count(o.i) = 1)")
# error: [unused-cte]
o7 = SQL("--sql\nSELECT i FROM t AS o WHERE EXISTS (WITH c AS (SELECT 1 FROM t AS w GROUP BY w.i HAVING count(o.i) > 1) SELECT 1)")
m5 = SQL("--sql\nSELECT max(i, 1), max(i), i AS tx FROM t WHERE max(i, 1) > 0 GROUP BY tx")
# error: [rejected-query] "SQLite rejects window `w`, which no WINDOW clause defines"
m6 = SQL("--sql\nSELECT sum(i) OVER w FROM t")
m7 = SQL("--sql\nSELECT i FROM t WINDOW v AS (w ORDER BY nope)")
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

```python
from sqlty import SQL

# error: [rejected-query] "MySQL rejects `SELECT *` with no FROM: it selects no columns"
a = SQL("-- sql\nSELECT *")
b = SQL("-- sql\nSELECT 1 = 'a', 1 + 'a', i LIKE 5 FROM t LIMIT 'a'")
# error: [rejected-query] "MySQL rejects a subquery of 2 columns where 1 is expected"
c = SQL("-- sql\nSELECT (SELECT i, tx FROM t LIMIT 1) AS a")
# error: [rejected-query] "MySQL rejects a subquery of 1 column where 2 are expected"
d = SQL("-- sql\nSELECT i FROM t WHERE (i, tx) IN (SELECT i FROM t)")
```

## DuckDB

```toml
[tool.sqlty]
dialect = "duckdb"
```

```python
from sqlty import SQL

# error: [rejected-query] "DuckDB rejects `SELECT *` with no FROM: it selects no columns"
a = SQL("--sql\nSELECT *")
# error: [rejected-query] "DuckDB rejects a query that skips parameter $2"
b = SQL("--sql\nSELECT $1::int, $3::int")
# error: [rejected-query] "DuckDB rejects a query that skips parameter $2"
c = SQL("--sql\nSELECT ?1::int, ?3::int")
```

## ClickHouse reads system.one

```toml
[tool.sqlty]
dialect = "clickhouse"
```

```python
from sqlty import SQL

# error:
a = SQL("--sql\nSELECT *")
```
