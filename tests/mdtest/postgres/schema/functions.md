# Functions in the schema

`CREATE FUNCTION ... RETURNS` gives calls their type: a scalar, a `SETOF`, or the
columns of `RETURNS TABLE (...)`. A built-in function of the same name wins.

## Scalar functions

`schema.sql`:

```sql
CREATE FUNCTION answer() RETURNS integer LANGUAGE sql AS 'SELECT 42';
CREATE FUNCTION full_name(first text, last text DEFAULT '') RETURNS text
    LANGUAGE sql AS $$ SELECT first || ' ' || last $$;
CREATE FUNCTION app.tags() RETURNS text[] LANGUAGE sql AS $$ SELECT ARRAY['a'] $$;
CREATE FUNCTION touch() RETURNS void LANGUAGE sql AS 'SELECT 1';
```

```sql
SELECT answer(), full_name('a'), full_name('a', 'b'), app.tags(), touch()
-- inferred: tuple[int | None, str | None, str | None, list[str] | None, None]
```

## Aggregates

`CREATE AGGREGATE` gives calls the type of the state, or of the final function when the
schema defines it. A call is an aggregate: its argument needs no `GROUP BY` key, and `WHERE`
does not allow it.

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE sales (shop text NOT NULL, amount integer NOT NULL);
CREATE FUNCTION as_text(integer) RETURNS text LANGUAGE sql AS 'SELECT $1::text';
CREATE AGGREGATE total(integer) (SFUNC = int4pl, STYPE = integer, INITCOND = '0');
CREATE AGGREGATE total_text(integer) (SFUNC = int4pl, STYPE = integer, FINALFUNC = as_text);
CREATE AGGREGATE total_abs(integer) (SFUNC = int4pl, STYPE = integer, FINALFUNC = int4abs);
CREATE AGGREGATE tally(*) (SFUNC = int8inc, STYPE = bigint, INITCOND = '0');
CREATE AGGREGATE old_total (BASETYPE = integer, SFUNC = int4pl, STYPE = integer);
CREATE AGGREGATE all_of(VARIADIC integer[]) (SFUNC = array_cat, STYPE = integer[]);
CREATE FUNCTION nth_step(integer[], integer) RETURNS integer[] LANGUAGE sql AS 'SELECT $1 || $2';
CREATE FUNCTION nth_final(integer[], integer) RETURNS integer LANGUAGE sql AS 'SELECT $1[$2]';
CREATE AGGREGATE nth(integer ORDER BY integer) (SFUNC = nth_step, STYPE = integer[], FINALFUNC = nth_final);
CREATE FUNCTION either(integer) RETURNS text LANGUAGE sql AS 'SELECT $1::text';
CREATE FUNCTION either(text) RETURNS integer LANGUAGE sql AS 'SELECT 1';
CREATE AGGREGATE total_either(integer) (SFUNC = int4pl, STYPE = integer, FINALFUNC = either);
CREATE AGGREGATE unread(integer) (SFUNC = int4pl, NOPE = 1);
```

```sql
SELECT shop, total(amount) AS a, total_text(amount) AS b, tally(*) AS c, old_total(amount) AS d, all_of(amount, 2) AS e, nth(1) WITHIN GROUP (ORDER BY amount) AS f, total_abs(amount) AS g, total_either(amount) AS h FROM sales GROUP BY shop
-- columns: shop: str (TEXT)
-- columns: a: int | None (INT)
-- columns: b: str | None (TEXT)
-- columns: c: int | None (BIGINT)
-- columns: d: int | None (INT)
-- columns: e: list[int] | None (ARRAY<INT>)
-- columns: f: int | None (INT)
-- columns: g: None (None)
-- columns: h: None (None)
```

```python
from sqlty import SQL

a = SQL("--sql\nSELECT shop, total(amount) AS a FROM sales GROUP BY shop HAVING total(amount) > 1")
b = SQL("--sql\nSELECT shop, total(amount) OVER (PARTITION BY shop) AS a FROM sales")
# error: [ungrouped-column] "column `sales.shop` must appear in GROUP BY or be used in an aggregate function"
c = SQL("--sql\nSELECT shop, total(amount) AS a FROM sales")
# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
d = SQL("--sql\nSELECT shop FROM sales WHERE total(amount) > 1")
e = SQL("--sql\nSELECT unread(amount) AS a FROM sales")
```

### An aggregate beside a function

A call is an aggregate only when no function or built-in of that name takes as many
arguments. Which one a call means depends on its arguments, so it stays untyped, as a call
with a polymorphic state type does.

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE t (id integer PRIMARY KEY, a integer NOT NULL, tx text NOT NULL);
CREATE FUNCTION same(text) RETURNS text LANGUAGE sql AS 'SELECT $1';
CREATE AGGREGATE same(integer) (SFUNC = int4pl, STYPE = integer);
CREATE AGGREGATE lower(integer) (SFUNC = int4pl, STYPE = integer);
CREATE AGGREGATE gathered(anyelement) (SFUNC = array_append, STYPE = anyarray, INITCOND = '{}');
```

```python
from sqlty import SQL

a = SQL("--sql\nSELECT same(tx), id FROM t")
b = SQL("--sql\nSELECT id FROM t WHERE same(tx) = 'x'")
c = SQL("--sql\nSELECT lower(tx), id FROM t WHERE lower(tx) = 'x'")
d = SQL("--sql\nSELECT same(a), count(*) FROM t")
```

```sql
SELECT gathered(a) AS a, lower(a) AS b, same(a) AS c, coalesce((SELECT lower(a) FROM t), 0) AS d FROM t
-- columns: a: None (None)
-- columns: b: None (None)
-- columns: c: None (None)
-- columns: d: int (INT)
```

## Nullability

A function may return NULL whatever its arguments, so a call is nullable. A `STRICT`
function, also spelled `RETURNS NULL ON NULL INPUT`, returns NULL when an argument is
NULL: a call is nullable only when an argument is.

`schema.sql`:

```sql
CREATE TABLE t (a INTEGER, b INTEGER NOT NULL);
CREATE FUNCTION loose(x integer) RETURNS integer LANGUAGE sql AS 'SELECT x';
CREATE FUNCTION tight(x integer) RETURNS integer STRICT LANGUAGE sql AS 'SELECT x';
CREATE FUNCTION spelled(x integer) RETURNS integer RETURNS NULL ON NULL INPUT LANGUAGE sql AS 'SELECT x';
CREATE FUNCTION called(x integer) RETURNS integer CALLED ON NULL INPUT LANGUAGE sql AS 'SELECT x';
```

```sql
SELECT loose(b), tight(a), tight(b), spelled(b), called(b) FROM t
-- inferred: tuple[int | None, int | None, int, int, int | None]
```

## The call decides the overload

Overloads are told apart by their number of arguments. A call no overload accepts,
and one that fits overloads returning different types, stay unknown.

`schema.sql`:

```sql
CREATE FUNCTION f(a integer) RETURNS integer LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION f(a integer, b integer) RETURNS text LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION g(a integer) RETURNS integer LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION g(a text) RETURNS text LANGUAGE sql AS 'SELECT 1';
```

```sql
SELECT f(1), f(1, 2)
-- inferred: tuple[int | None, str | None]

SELECT f()
-- inferred: None

SELECT g(1)
-- inferred: None
```

## CREATE OR REPLACE

`schema.sql`:

```sql
CREATE FUNCTION answer() RETURNS integer LANGUAGE sql AS 'SELECT 42';
CREATE OR REPLACE FUNCTION answer() RETURNS bigint LANGUAGE sql AS 'SELECT 42';
```

```sql
SELECT answer()
-- inferred: tuple[int | None]
```

## DROP FUNCTION

`schema.sql`:

```sql
CREATE FUNCTION f(a integer) RETURNS integer LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION f(a text) RETURNS text LANGUAGE sql AS 'SELECT 1';
DROP FUNCTION f(text);
CREATE FUNCTION gone() RETURNS integer LANGUAGE sql AS 'SELECT 1';
DROP FUNCTION gone;
```

```sql
SELECT f(1)
-- inferred: tuple[int | None]

SELECT gone()
-- inferred: None
```

## Enum and domain results

`schema.sql`:

```sql
CREATE TYPE status AS ENUM ('new', 'done');
CREATE DOMAIN percent AS integer;
CREATE FUNCTION current_status() RETURNS status LANGUAGE sql AS $$ SELECT 'new'::status $$;
CREATE FUNCTION share() RETURNS percent LANGUAGE sql AS 'SELECT 1';
```

```sql
SELECT current_status(), share()
-- inferred: tuple[typing.Literal['new', 'done'] | None, int | None]
```

## Set-returning functions in FROM

`RETURNS TABLE`, `SETOF` a table and `OUT` parameters give the columns of the
row; `SETOF` a scalar type gives one column named like the function. A table's
row type without `SETOF` gives one row of the table's columns, each nullable: a
function that returns `NULL` gives a row of NULLs.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
CREATE FUNCTION active_users(since date) RETURNS TABLE (id integer, name text, seen timestamptz)
    LANGUAGE sql AS 'SELECT 1, ''a'', now()';
CREATE FUNCTION all_users() RETURNS SETOF users LANGUAGE sql AS 'SELECT * FROM users';
CREATE FUNCTION first_user() RETURNS users LANGUAGE sql AS 'SELECT * FROM users LIMIT 1';
CREATE FUNCTION ids() RETURNS SETOF integer LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION bounds(IN a integer, OUT lo integer, OUT hi integer)
    LANGUAGE sql AS 'SELECT a, a';
CREATE VIEW named AS SELECT id, upper(name) AS shout FROM users WHERE name IS NOT NULL;
CREATE FUNCTION named_users() RETURNS SETOF named LANGUAGE sql AS 'SELECT * FROM named';
```

```sql
SELECT * FROM active_users('2024-01-01')
-- inferred: tuple[int | None, str | None, datetime.datetime | None]

SELECT u.id, u.seen FROM active_users('2024-01-01') AS u
-- inferred: tuple[int | None, datetime.datetime | None]

SELECT * FROM all_users()
-- inferred: tuple[int, str | None]

SELECT * FROM ids()
-- inferred: tuple[int]

SELECT * FROM first_user()
-- inferred: tuple[int | None, str | None]

SELECT u.id FROM first_user() AS u
-- inferred: tuple[int | None]

SELECT lo, hi FROM bounds(3)
-- inferred: tuple[int | None, int | None]

-- The same function under `LATERAL` reads the relations before it, and a `LEFT JOIN`
-- makes its columns nullable.
SELECT a.seen, b.id FROM users u
CROSS JOIN LATERAL active_users('2024-01-01') AS a
LEFT JOIN LATERAL all_users() AS b ON b.id = u.id
-- inferred: tuple[datetime.datetime | None, int | None]

SELECT b.id FROM users u, LATERAL all_users() AS b
-- inferred: tuple[int]

-- `SETOF` a view gives the view's columns:
SELECT * FROM named_users()
-- inferred: tuple[int, str]
```

## SETOF a view defined later

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
CREATE FUNCTION later() RETURNS SETOF named LANGUAGE sql AS 'SELECT * FROM named';
CREATE VIEW named AS SELECT id, name FROM users;
```

```sql
SELECT * FROM later()
-- inferred: tuple[int, str | None]
```

## SETOF a table of unknown shape

`schema.sql`:

```sql
CREATE TABLE copy (LIKE nowhere);
CREATE FUNCTION copies() RETURNS SETOF copy LANGUAGE sql AS 'SELECT * FROM copy';
```

```sql
SELECT * FROM copies()
-- inferred: None
```

## Planner hints

`ROWS`, `COST`, `LEAKPROOF` and `SUPPORT` only guide the planner, so a function
with them keeps its type. `pg_dump` writes them after the language.

`schema.sql`:

```sql
CREATE FUNCTION accepted(ids integer[]) RETURNS SETOF integer
    LANGUAGE sql STABLE ROWS 1 PARALLEL SAFE
    AS $_$ SELECT x FROM unnest($1) AS x $_$;
CREATE FUNCTION admission(ids integer[]) RETURNS TABLE(admitted boolean)
    LANGUAGE sql STABLE COST 10 LEAKPROOF ROWS 1
    AS $_$ SELECT EXISTS (SELECT FROM accepted($1)) $_$;
CREATE TABLE support (id integer NOT NULL);
CREATE FUNCTION tickets() RETURNS SETOF support
    LANGUAGE sql STABLE ROWS 1e+06
    AS $_$ SELECT * FROM support $_$;
```

```sql
SELECT * FROM accepted('{1}')
-- inferred: tuple[int]

SELECT a.admitted FROM admission('{1}') AS a
-- inferred: tuple[bool | None]

-- A type named `support` is the return type, not a `SUPPORT` hint, and `pg_dump`
-- writes a large estimate in exponent form.
SELECT id FROM tickets()
-- inferred: tuple[int]
```

## A function whose definition sqlparser cannot read

A later definition that cannot be read leaves the function untyped, rather than
keeping the earlier return type.

`schema.sql`:

```sql
CREATE FUNCTION f() RETURNS integer LANGUAGE sql AS 'SELECT 1';
CREATE OR REPLACE FUNCTION f() RETURNS text LANGUAGE sql AS 'SELECT 1' SECURITY NONSENSE;
```

```sql
SELECT f()
-- inferred: None
```
