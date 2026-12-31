# Literal values from CHECK constraints and domains

A column limited by `CHECK (col IN (...))`, `CHECK (col = 'a' OR col = 'b')` or
`CHECK (col = ANY (ARRAY[...]))` is a `typing.Literal` of the listed values when it is a
text or integer column, or a `CHAR(n)` column whose values are all `n` characters long.
So is a column of a domain with such a `CHECK (VALUE IN (...))`.
The SQL type stays the column's own. A `CHECK` that is not a plain list of constants
gives no values, and neither does a list of more than 32.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Column CHECK

`schema.sql`:

```sql
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN ('pending', 'paid', 'refunded')),
    priority INTEGER CHECK (priority IN (1, 2, 3)),
    channel VARCHAR(10) CHECK (channel = 'web' OR channel = 'app' OR channel IS NULL),
    note TEXT
);
```

```sql
SELECT status, priority, channel, note FROM orders
-- columns: status: typing.Literal['pending', 'paid', 'refunded'] (TEXT)
-- columns: priority: typing.Literal[1, 2, 3] | None (INT)
-- columns: channel: typing.Literal['web', 'app'] | None (VARCHAR(10))
-- columns: note: str | None (TEXT)
```

The rewrite writes the literals into the row type.

```python
q = "--sql\nSELECT status, priority, note FROM orders"
# rewritten: q = SQL[tuple[typing.Literal['pending', 'paid', 'refunded'], typing.Literal[1, 2, 3] | None, str | None]]("--sql\nSELECT status, priority, note FROM orders")
```

## ANY (ARRAY[...]), with the casts pg_dump writes

`schema.sql`:

```sql
CREATE TABLE tickets (
    id INTEGER PRIMARY KEY,
    state TEXT CHECK (state = ANY (ARRAY['open', 'closed'])),
    kind VARCHAR(8) CHECK (((kind)::text = ANY ((ARRAY['bug'::character varying, 'task'::character varying])::text[])))
);
```

```sql
SELECT state, kind FROM tickets
-- columns: state: typing.Literal['open', 'closed'] | None (TEXT)
-- columns: kind: typing.Literal['bug', 'task'] | None (VARCHAR(8))
```

## Table CHECK, and a CHECK of several conditions

`schema.sql`:

```sql
CREATE TABLE jobs (
    id INTEGER PRIMARY KEY,
    state TEXT,
    attempts INTEGER,
    CONSTRAINT jobs_state CHECK (state IN ('queued', 'running', 'done')),
    CHECK (attempts >= 0 AND attempts IN (0, 1, 2))
);
```

```sql
SELECT state, attempts FROM jobs
-- columns: state: typing.Literal['queued', 'running', 'done'] | None (TEXT)
-- columns: attempts: typing.Literal[0, 1, 2] | None (INT)
```

## Two CHECKs on a column

Two `CHECK`s on a column leave the values both allow.

`schema.sql`:

```sql
CREATE TABLE jobs (
    id INTEGER PRIMARY KEY,
    state TEXT CHECK (state IN ('queued', 'running', 'done')) CHECK (state IN ('running', 'done', 'failed'))
);
```

```sql
SELECT state FROM jobs
-- columns: state: typing.Literal['running', 'done'] | None (TEXT)
```

## Conditions that do not list values give none

`schema.sql`:

```sql
CREATE TABLE t (
    id INTEGER PRIMARY KEY,
    a TEXT CHECK (a <> ''),
    b TEXT CHECK (a IN ('x') OR length(b) > 3),
    c TEXT CHECK (c NOT IN ('x')),
    d TEXT CHECK (d IN ('a', 'b') OR d LIKE 'z%'),
    e INTEGER CHECK (e IN (1, 2)) NOT NULL
);
```

```sql
SELECT a, b, c, d, e FROM t
-- columns: a: str | None (TEXT)
-- columns: b: str | None (TEXT)
-- columns: c: str | None (TEXT)
-- columns: d: str | None (TEXT)
-- columns: e: typing.Literal[1, 2] (INT)
```

## Types that cannot hold the values

A `CHAR(n)` column returns its values padded, so it keeps its type, and so does a column
whose values are of another kind than its type.

`schema.sql`:

```sql
CREATE TABLE t (
    id INTEGER PRIMARY KEY,
    code CHAR(2) CHECK (code IN ('a', 'b')),
    n INTEGER CHECK (n IN ('1', '2')),
    s TEXT CHECK (s IN (1, 2))
);
```

```sql
SELECT code, n, s FROM t
-- columns: code: str | None (CHAR(2))
-- columns: n: int | None (INT)
-- columns: s: str | None (TEXT)
```

## CHAR(n) values as long as n

A `CHAR(n)` value of `n` characters comes back as it was written, so a flag column is a
`Literal` of its values. `CHARACTER` without a length is `CHAR(1)`.

`schema.sql`:

```sql
CREATE TABLE person (
    id INTEGER PRIMARY KEY,
    has_pets CHAR(1) NOT NULL CHECK (has_pets IN ('Y', 'N')),
    grade CHARACTER CHECK (grade = 'A' OR grade = 'B'),
    code CHAR(2) CHECK (code IN ('ab', 'c'))
);
```

```sql
SELECT has_pets, grade, code FROM person
-- columns: has_pets: typing.Literal['Y', 'N'] (CHAR(1))
-- columns: grade: typing.Literal['A', 'B'] | None (CHAR)
-- columns: code: str | None (CHAR(2))
```

## More than 32 values

`schema.sql`:

```sql
CREATE TABLE big (
    id INTEGER PRIMARY KEY,
    code INTEGER CHECK (code IN (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33))
);
```

```sql
SELECT code FROM big
-- columns: code: int | None (INT)
```

## Domains

`schema.sql`:

```sql
CREATE DOMAIN status AS text CHECK (VALUE IN ('new', 'done'));
CREATE DOMAIN final_status AS status CHECK (VALUE <> 'new');
CREATE DOMAIN grade AS integer CHECK (VALUE = ANY (ARRAY[1, 2, 3]));
CREATE DOMAIN percent AS integer CHECK (VALUE BETWEEN 0 AND 100);
CREATE TABLE items (
    id INTEGER PRIMARY KEY,
    status status NOT NULL,
    grade grade,
    percent percent,
    history status[]
);
```

```sql
SELECT status, grade, percent FROM items
-- columns: status: typing.Literal['new', 'done'] (TEXT)
-- columns: grade: typing.Literal[1, 2, 3] | None (INT)
-- columns: percent: int | None (INT)
```

### Cast to a domain

A cast to a domain gives its values.

```sql
SELECT 'x'::status AS s, id::grade AS g FROM items
-- columns: s: typing.Literal['new', 'done'] (TEXT)
-- columns: g: typing.Literal[1, 2, 3] (INT)
```

## Domain over a domain

A domain over a domain intersects the values of both `CHECK`s that list them.

`schema.sql`:

```sql
CREATE DOMAIN status AS text CHECK (VALUE IN ('new', 'open', 'done'));
CREATE DOMAIN closed AS status CHECK (VALUE IN ('done', 'dropped'));
CREATE TABLE items (id INTEGER PRIMARY KEY, state closed NOT NULL);
```

```sql
SELECT state FROM items
-- columns: state: typing.Literal['done'] (TEXT)
```

## ALTER TABLE

`ADD CONSTRAINT ... CHECK` limits the column, unless it is `NOT VALID` (rows already
there may break it); changing the column type forgets the values.

`schema.sql`:

```sql
CREATE TABLE t (id INTEGER PRIMARY KEY, a TEXT, b TEXT, d TEXT CHECK (d IN ('y')), e TEXT CHECK (e IN ('z')));
ALTER TABLE t ADD CONSTRAINT a_values CHECK (a IN ('p', 'q'));
ALTER TABLE t ADD CONSTRAINT b_values CHECK (b IN ('p', 'q')) NOT VALID;
ALTER TABLE t ALTER COLUMN d TYPE varchar(5);
```

```sql
SELECT a, b, d, e FROM t
-- columns: a: typing.Literal['p', 'q'] | None (TEXT)
-- columns: b: str | None (TEXT)
-- columns: d: str | None (VARCHAR(5))
-- columns: e: typing.Literal['z'] | None (TEXT)
```

## DROP CONSTRAINT

A constraint is followed by its name: the one written after `CONSTRAINT`, or the one
PostgreSQL gives it, `<table>_<column>_check` for a `CHECK` that reads one column and
`<table>_check` otherwise, with `1`, `2`, ... after a name already taken. Dropping it forgets
its values and keeps the others'.

`schema.sql`:

```sql
CREATE TABLE t (
    id INTEGER PRIMARY KEY,
    c TEXT CHECK (c IN ('x', 'y')) CHECK (c IN ('y', 'z')),
    e TEXT CHECK (e IN ('z')),
    f TEXT CONSTRAINT f_values CHECK (f IN ('a')),
    g TEXT CHECK (g IN ('b')),
    h TEXT UNIQUE,
    CHECK (id > 0 OR c = 'y')
);
ALTER TABLE t ADD CHECK (g IN ('b', 'c'));
ALTER TABLE t DROP CONSTRAINT t_c_check1;
ALTER TABLE t DROP CONSTRAINT f_values;
ALTER TABLE t DROP CONSTRAINT t_g_check;
ALTER TABLE t DROP CONSTRAINT t_check;
ALTER TABLE t DROP CONSTRAINT t_h_key;
```

```sql
SELECT c, e, f, g FROM t
-- columns: c: typing.Literal['x', 'y'] | None (TEXT)
-- columns: e: typing.Literal['z'] | None (TEXT)
-- columns: f: str | None (TEXT)
-- columns: g: typing.Literal['b', 'c'] | None (TEXT)
```

### A dropped name is given again

The next `CHECK` on the column takes the name of a dropped one, as in PostgreSQL.

`schema.sql`:

```sql
CREATE TABLE t (
    id INTEGER PRIMARY KEY,
    c TEXT CHECK (c IN ('w', 'x', 'y')) CHECK (c IN ('w', 'x', 'z')) CHECK (c IN ('w', 'x', 'y', 'z'))
);
ALTER TABLE t DROP CONSTRAINT t_c_check1;
ALTER TABLE t ADD CHECK (c IN ('w', 'z'));
ALTER TABLE t DROP CONSTRAINT t_c_check;
ALTER TABLE t ADD CHECK (c IN ('x', 'y'));
ALTER TABLE t DROP CONSTRAINT t_c_check;
```

```sql
SELECT c FROM t
-- columns: c: typing.Literal['w', 'z'] | None (TEXT)
```

### When the name is not known

A constraint dropped where sqlty cannot tell the names, as after a column changed, still
forgets the values of every column.

`schema.sql`:

```sql
CREATE TABLE t (id INTEGER PRIMARY KEY, c TEXT CHECK (c IN ('x')), e TEXT CHECK (e IN ('z')));
ALTER TABLE t ADD COLUMN d TEXT;
ALTER TABLE t DROP CONSTRAINT t_c_check;
```

```sql
SELECT c, e FROM t
-- columns: c: None (None)
-- columns: e: None (None)
```

So does one on a table that inherits its columns, one after a `CHECK ... NOT VALID`, which
also takes a name, one after a `CHECK` written before a column, which PostgreSQL names in
the order written, and one on a table with a name longer than PostgreSQL's 63 bytes, which
PostgreSQL shortens.

`schema.sql`:

```sql
CREATE TABLE parent (id INTEGER PRIMARY KEY);
CREATE TABLE child (c TEXT CHECK (c IN ('x')), e TEXT CHECK (e IN ('z'))) INHERITS (parent);
ALTER TABLE child DROP CONSTRAINT child_c_check;
CREATE TABLE n (c TEXT CHECK (c IN ('x')), e TEXT CHECK (e IN ('z')));
ALTER TABLE n ADD CHECK (c <> 'y') NOT VALID;
ALTER TABLE n DROP CONSTRAINT n_c_check;
CREATE TABLE o (CHECK (c IN ('x', 'y')), c TEXT CHECK (c IN ('y')), e TEXT CHECK (e IN ('z')));
ALTER TABLE o DROP CONSTRAINT o_c_check;
CREATE TABLE a_table_whose_name_is_long (
    a_column_whose_name_is_long_too_and_more TEXT CHECK (a_column_whose_name_is_long_too_and_more IN ('x')),
    e TEXT CHECK (e IN ('z'))
);
ALTER TABLE a_table_whose_name_is_long DROP CONSTRAINT a_table_whose_name_is_long_e_check;
```

```sql
SELECT c, e FROM child
-- columns: c: str | None (TEXT)
-- columns: e: str | None (TEXT)

SELECT c, e FROM n
-- columns: c: str | None (TEXT)
-- columns: e: str | None (TEXT)

SELECT c, e FROM o
-- columns: c: str | None (TEXT)
-- columns: e: str | None (TEXT)

SELECT a_column_whose_name_is_long_too_and_more AS c, e FROM a_table_whose_name_is_long
-- columns: c: str | None (TEXT)
-- columns: e: str | None (TEXT)
```

### MySQL

MySQL names a `CHECK` `<table>_chk_<n>`; its values are not tracked, and a dropped one
still forgets the table's non-null groups.

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (
    id INT PRIMARY KEY, kind VARCHAR(4) NOT NULL, a INT, b INT,
    CHECK ((kind = 'a' AND a IS NOT NULL) OR (kind = 'b' AND b IS NOT NULL))
);
ALTER TABLE t DROP CONSTRAINT t_chk_1;
```

```sql
SELECT a FROM t WHERE kind = 'a'
-- columns: a: int | None (INT)
```

## ALTER DOMAIN

An `ALTER DOMAIN` that changes a constraint leaves the domain's Python type unknown.

`schema.sql`:

```sql
CREATE DOMAIN status AS text CHECK (VALUE IN ('new', 'done'));
CREATE TABLE items (id INTEGER PRIMARY KEY, status status NOT NULL);
ALTER DOMAIN status DROP CONSTRAINT status_check;
```

```sql
SELECT status FROM items
-- columns: status: None (STATUS)
```

## Views, CTEs and subqueries carry the values

`schema.sql`:

```sql
CREATE TABLE orders (id INTEGER PRIMARY KEY, status TEXT NOT NULL CHECK (status IN ('pending', 'paid')));
CREATE VIEW order_status AS SELECT id, status, 'order' AS kind FROM orders;
```

```sql
SELECT status, kind FROM order_status
-- columns: status: typing.Literal['pending', 'paid'] (TEXT)
-- columns: kind: typing.Literal['order'] (TEXT)

WITH o AS (SELECT status FROM orders) SELECT status FROM (SELECT status FROM o) t
-- columns: status: typing.Literal['pending', 'paid'] (TEXT)
```

## UNION, CASE and COALESCE with a column of values

`schema.sql`:

```sql
CREATE TABLE orders (id INTEGER PRIMARY KEY, status TEXT NOT NULL CHECK (status IN ('pending', 'paid')));
CREATE TABLE refunds (id INTEGER PRIMARY KEY, status TEXT NOT NULL CHECK (status IN ('paid', 'refunded')));
```

```sql
SELECT status FROM orders UNION SELECT status FROM refunds
-- columns: status: typing.Literal['pending', 'paid', 'refunded'] (TEXT)

-- A constant joins the values; a column of unknown values widens them.
SELECT status FROM orders UNION ALL SELECT 'cancelled'
-- columns: status: typing.Literal['pending', 'paid', 'cancelled'] (TEXT)

SELECT status FROM orders UNION ALL SELECT name::TEXT FROM (SELECT 'x' AS name) t
-- columns: status: str (TEXT)

SELECT COALESCE(status, 'none') AS a, CASE WHEN id > 1 THEN status ELSE 'first' END AS b,
       CASE WHEN id > 1 THEN status ELSE name END AS c
FROM (SELECT o.id, o.status, 'n'::TEXT AS name FROM orders o) t
-- columns: a: typing.Literal['pending', 'paid', 'none'] (TEXT)
-- columns: b: typing.Literal['pending', 'paid', 'first'] (TEXT)
-- columns: c: str (TEXT)

-- A function of the column gives the plain type.
SELECT upper(status) AS up, status || '!' AS bang, lower(status)::TEXT AS low
FROM orders
-- columns: up: str (TEXT)
-- columns: bang: str (TEXT)
-- columns: low: str (TEXT)

SELECT MAX(status) AS biggest FROM orders
-- columns: biggest: typing.Literal['pending', 'paid'] | None (TEXT)
```

## Enums

An enum keeps all its labels in a union with a constant or another value set of the same
enum.

`schema.sql`:

```sql
CREATE TYPE mood AS ENUM ('sad', 'ok', 'happy');
CREATE TABLE people (id INTEGER PRIMARY KEY, mood mood NOT NULL, other mood);
```

```sql
SELECT mood FROM people UNION SELECT other FROM people
-- columns: mood: typing.Literal['sad', 'ok', 'happy'] | None (MOOD)

SELECT mood, CASE WHEN id > 1 THEN mood ELSE 'sad' END AS m FROM people
-- columns: mood: typing.Literal['sad', 'ok', 'happy'] (MOOD)
-- columns: m: typing.Literal['sad', 'ok', 'happy'] (MOOD)
```

## Collations and citext

A collation may equate different strings (a nondeterministic one, `citext`), so the values a
`CHECK` lists do not bound the stored ones. `"C"` and `POSIX` are exact.

`schema.sql`:

```sql
CREATE DOMAIN loose AS text COLLATE "und-x-icu" CHECK (VALUE IN ('a', 'b'));
CREATE DOMAIN exact AS text COLLATE "C" CHECK (VALUE IN ('a', 'b'));
CREATE DOMAIN folded AS citext CHECK (VALUE IN ('a', 'b'));
CREATE DOMAIN tight AS text CHECK (VALUE IN ('a', 'b'));
CREATE TABLE t (
    id INTEGER PRIMARY KEY,
    a TEXT COLLATE "und-x-icu" CHECK (a IN ('a', 'b')),
    b TEXT COLLATE "C" CHECK (b IN ('a', 'b')),
    c loose,
    d exact,
    e folded,
    f tight COLLATE "und-x-icu",
    g tight
);
```

```sql
SELECT a, b, c, d, e, f, g FROM t
-- columns: a: str | None (TEXT)
-- columns: b: typing.Literal['a', 'b'] | None (TEXT)
-- columns: c: str | None (TEXT)
-- columns: d: str | None (TEXT)
-- columns: e: str | None (CITEXT)
-- columns: f: str | None (TEXT)
-- columns: g: typing.Literal['a', 'b'] | None (TEXT)
```

## Repeated values

`schema.sql`:

```sql
CREATE TABLE t (id INTEGER PRIMARY KEY, a TEXT CHECK (a IN ('x', 'y', 'x')), b INTEGER CHECK (b = ANY (ARRAY[1, 1, 2])));
```

```sql
SELECT a, b FROM t
-- columns: a: typing.Literal['x', 'y'] | None (TEXT)
-- columns: b: typing.Literal[1, 2] | None (INT)
```

## Views over a table whose constraint is dropped

A view typed while the `CHECK` held would keep its values, so dropping the constraint widens the
view columns that read them. Enum labels and constants stay.

`schema.sql`:

```sql
CREATE TYPE mood AS ENUM ('sad', 'ok');
CREATE TABLE t (id INTEGER PRIMARY KEY, s TEXT CHECK (s IN ('a', 'b')), m mood);
CREATE VIEW v AS SELECT s, m, 'k' AS kind FROM t;
ALTER TABLE t DROP CONSTRAINT t_s_check;
CREATE VIEW w AS SELECT s FROM t;
```

```sql
SELECT s, m, kind FROM v
-- columns: s: str | None (TEXT)
-- columns: m: typing.Literal['sad', 'ok'] | None (MOOD)
-- columns: kind: typing.Literal['k'] (TEXT)

SELECT s FROM w
-- columns: s: str | None (TEXT)
```

## A dropped constraint widens only the views that rely on it

A view column keeps its values unless they come from a column that lost its `CHECK`, also after
that column is renamed.

`schema.sql`:

```sql
CREATE TABLE t (id INTEGER NOT NULL, s TEXT NOT NULL CHECK (s IN ('a', 'b')), k TEXT NOT NULL CHECK (k IN ('x', 'y')));
CREATE TABLE o (id INTEGER NOT NULL, r TEXT NOT NULL CHECK (r IN ('p', 'q')), n INTEGER CONSTRAINT n_pos CHECK (n > 0));
CREATE TABLE renamed (old TEXT NOT NULL CHECK (old IN ('i', 'j')));
CREATE VIEW v AS SELECT t.s, t.k, o.r, 'c' AS kind FROM t, o;
CREATE VIEW nested AS SELECT s AS s2, kind FROM v;
CREATE VIEW mixed AS SELECT s AS either FROM t UNION ALL SELECT r FROM o;
CREATE VIEW filtered AS SELECT s, r FROM t, o WHERE s = 'a' AND r = 'p';
CREATE VIEW before AS SELECT old FROM renamed;
ALTER TABLE o DROP CONSTRAINT n_pos;
ALTER TABLE t DROP CONSTRAINT t_s_check;
ALTER TABLE renamed RENAME COLUMN old TO new;
ALTER TABLE renamed DROP CONSTRAINT renamed_old_check;
```

```sql
SELECT s, k, r, kind FROM v
-- columns: s: str (TEXT)
-- columns: k: typing.Literal['x', 'y'] (TEXT)
-- columns: r: typing.Literal['p', 'q'] (TEXT)
-- columns: kind: typing.Literal['c'] (TEXT)

SELECT s2, kind FROM nested
-- columns: s2: str (TEXT)
-- columns: kind: typing.Literal['c'] (TEXT)

SELECT either FROM mixed
-- columns: either: str (TEXT)

SELECT s, r FROM filtered
-- columns: s: str (TEXT)
-- columns: r: typing.Literal['p'] (TEXT)

SELECT old FROM before
-- columns: old: str (TEXT)
```

## A set narrowed by two constraints

In `v`, `r` is `'p'` only while `s` cannot be `'c'`. In `w`, `st` is `'m'` only while `pairs` holds.

`schema.sql`:

```sql
CREATE TABLE t (s TEXT NOT NULL CONSTRAINT s_values CHECK (s IN ('a', 'b')));
CREATE TABLE o (r TEXT NOT NULL CHECK (r IN ('p', 'q')), kind TEXT NOT NULL CHECK (kind IN ('i', 'j')));
CREATE TABLE e (
    kind TEXT NOT NULL,
    a INTEGER,
    st TEXT NOT NULL CHECK (st IN ('m', 'n')),
    CONSTRAINT pairs CHECK ((kind = 'a' AND st = 'm' AND a IS NOT NULL) OR (kind = 'b' AND st = 'n' AND a IS NULL))
);
CREATE VIEW v AS SELECT r FROM t, o WHERE ((s = 'a' AND r = 'p') OR (s = 'c' AND r = 'q')) AND s <> 'b';
CREATE VIEW w AS SELECT st FROM e WHERE kind = 'a';
CREATE VIEW plain AS SELECT kind FROM o;
ALTER TABLE e DROP CONSTRAINT pairs;
ALTER TABLE t DROP CONSTRAINT s_values;
CREATE VIEW later AS SELECT r FROM t, o WHERE ((s = 'a' AND r = 'p') OR (s = 'c' AND r = 'q')) AND s <> 'b';
```

```sql
SELECT v.r, w.st, plain.kind, later.r AS now FROM v, w, plain, later
-- columns: r: str (TEXT)
-- columns: st: str (TEXT)
-- columns: kind: typing.Literal['i', 'j'] (TEXT)
-- columns: now: typing.Literal['p', 'q'] (TEXT)
```

## A copied table outlives the constraint of its source

`schema.sql`:

```sql
CREATE TABLE t (s TEXT NOT NULL CONSTRAINT s_values CHECK (s IN ('a', 'b')));
CREATE TABLE copied AS SELECT s FROM t;
CREATE TABLE twin (LIKE t INCLUDING ALL);
CREATE VIEW source AS SELECT s FROM t;
CREATE TABLE u (s TEXT NOT NULL CONSTRAINT u_values CHECK (s IN ('a', 'b')));
CREATE TABLE u_copy AS SELECT s FROM u;
ALTER TABLE u DROP CONSTRAINT u_values;
ALTER TABLE twin DROP CONSTRAINT s_values;
```

```sql
SELECT s FROM copied WHERE s = 'zz'
-- columns: s: str (TEXT)

SELECT s FROM u_copy
-- columns: s: str | None (TEXT)

SELECT s FROM source
-- columns: s: typing.Literal['a', 'b'] (TEXT)
```

## A constraint dropped from a table SQLTy cannot read

`schema.sql`:

```sql
CREATE TABLE t (id INTEGER, s TEXT NOT NULL CHECK (s IN ('a', 'b')));
CREATE TABLE o (r TEXT NOT NULL CHECK (r IN ('p', 'q')));
CREATE VIEW v AS SELECT s, r, 'c' AS kind FROM t, o;
ALTER TABLE t ADD COLUMN y TEXT STORAGE external;
ALTER TABLE t DROP CONSTRAINT t_s_check;
```

```sql
SELECT s, r, kind FROM v
-- columns: s: str (TEXT)
-- columns: r: str (TEXT)
-- columns: kind: typing.Literal['c'] (TEXT)
```

## A dropped constraint SQLTy cannot name

A renamed column leaves the names of the table's constraints unknown.

`schema.sql`:

```sql
CREATE TYPE k AS ENUM ('a', 'b');
CREATE TABLE e (kind k NOT NULL, a INTEGER, n INTEGER NOT NULL, CONSTRAINT pairs CHECK
    (CASE WHEN kind = 'a' THEN n = 1 AND a IS NOT NULL ELSE n = 2 AND a IS NULL END));
CREATE TABLE o (r TEXT NOT NULL CHECK (r IN ('p', 'q')));
CREATE VIEW w AS SELECT r FROM e, o WHERE ((n = 1 AND r = 'p') OR (n = 2 AND r = 'q')) AND kind = 'a';
CREATE VIEW more AS SELECT r FROM w UNION ALL SELECT 'z';
ALTER TABLE e RENAME COLUMN kind TO renamed;
ALTER TABLE e DROP CONSTRAINT pairs;
```

```sql
SELECT w.r, more.r AS again FROM w, more
-- columns: r: str (TEXT)
-- columns: again: str (TEXT)
```

## An enum column gets its labels back

The labels are those of the column's own type, also when another schema has a type of that name.

`schema.sql`:

```sql
CREATE SCHEMA app;
CREATE TYPE m AS ENUM ('x', 'y');
CREATE TYPE app.m AS ENUM ('m', 'n', 'o');
CREATE TYPE "Mood" AS ENUM ('sad', 'ok');
CREATE DOMAIN d AS TEXT CHECK (VALUE IN ('i', 'j', 'k'));
CREATE TABLE one (
    st app.m NOT NULL,
    mood "Mood" NOT NULL,
    d d NOT NULL,
    CONSTRAINT st_values CHECK (st IN ('m')),
    CONSTRAINT mood_values CHECK (mood IN ('ok')),
    CONSTRAINT d_values CHECK (d IN ('i'))
);
CREATE TABLE e (kind TEXT NOT NULL, a INTEGER, st app.m NOT NULL, CONSTRAINT pairs CHECK
    (CASE WHEN kind = 'a' THEN st = 'm' AND a IS NOT NULL ELSE st = 'm' AND a IS NULL END));
CREATE VIEW v AS SELECT st, mood, d FROM one;
CREATE VIEW w AS SELECT st FROM e WHERE st <> 'o';
CREATE VIEW both AS SELECT st FROM one UNION ALL SELECT st FROM e;
CREATE TABLE copied AS SELECT st FROM one;
ALTER TABLE one DROP CONSTRAINT st_values;
ALTER TABLE one DROP CONSTRAINT mood_values;
ALTER TABLE one DROP CONSTRAINT d_values;
ALTER TABLE e DROP CONSTRAINT pairs;
```

```sql
SELECT st, mood, d FROM v
-- columns: st: typing.Literal['m', 'n', 'o'] (M)
-- columns: mood: typing.Literal['sad', 'ok'] (MOOD)
-- columns: d: typing.Literal['i', 'j', 'k'] (TEXT)

SELECT w.st, both.st AS either FROM w, both
-- columns: st: typing.Literal['m', 'n', 'o'] (M)
-- columns: either: typing.Literal['m', 'n', 'o'] (M)

SELECT st FROM copied
-- columns: st: typing.Literal['m', 'n', 'o'] | None (M)
```

## A copy of an enum column has no `CHECK`

`schema.sql`:

```sql
CREATE TYPE m AS ENUM ('m', 'n');
CREATE TABLE t (st m NOT NULL CHECK (st IN ('m')));
CREATE TABLE copied AS SELECT st FROM t;
```

```sql
SELECT t.st, copied.st AS copy FROM t, copied
-- columns: st: typing.Literal['m'] (M)
-- columns: copy: typing.Literal['m', 'n'] | None (M)
```
