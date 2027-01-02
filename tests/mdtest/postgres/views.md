# Views in the schema

A `CREATE VIEW` in the schema becomes a table whose columns are typed from its
query. Views are analyzed in order, so a view may read the views before it.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL CHECK (name <> ''), age INTEGER, role TEXT NOT NULL CHECK (role IN ('admin', 'member')));
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER, total NUMERIC(10, 2));
-- view columns
CREATE VIEW user_names AS SELECT id, name FROM users;
-- column list, aliases and expressions
CREATE VIEW order_stats (uid, orders, spent) AS
    SELECT user_id, COUNT(*), SUM(total) FROM orders GROUP BY user_id;
CREATE VIEW labelled AS SELECT id AS order_id, total::TEXT AS label FROM orders;
-- views over views
CREATE VIEW adults AS SELECT id, name, age FROM users WHERE age >= 18;
CREATE VIEW adult_names AS SELECT name FROM adults;
-- create or replace, materialized views and qualified names
CREATE VIEW v AS SELECT name FROM users;
CREATE OR REPLACE VIEW v AS SELECT id, name FROM users;
CREATE MATERIALIZED VIEW public.counts AS SELECT age, COUNT(*) AS n FROM users GROUP BY age;
-- pg_dump style views
CREATE VIEW public.user_orders AS
 SELECT u.name,
    o.total
   FROM (public.users u
     JOIN public.orders o ON ((o.user_id = u.id)))
  WHERE (o.total > (0)::numeric);
-- unresolvable columns stay unknown
CREATE VIEW mixed AS SELECT id, name, id + 1 AS next_id, missing_column FROM users;
CREATE VIEW opaque AS SELECT * FROM not_in_schema;
-- syntax the schema reads as it reads it in queries
CREATE VIEW local_times AS SELECT now() AT LOCAL AS at_local, COLLATION FOR ('x'::text) AS coll;
CREATE VIEW xml_texts AS SELECT xmlserialize(content '<a/>'::xml AS text) AS doc, xmlpi(name php, 'echo') AS pi;
CREATE TABLE wrapped (id INTEGER NOT NULL, tags JSONB DEFAULT JSON_QUERY(jsonb '[1]', '$[*]' WITH WRAPPER));
```

## View columns

```sql
SELECT id, name FROM user_names
-- inferred: tuple[int, str]

-- `SELECT *` and qualified columns work too:
SELECT * FROM user_names
-- inferred: tuple[int, str]

SELECT v.name FROM user_names v
-- inferred: tuple[str]

-- Column list, aliases and expressions
SELECT uid, orders, spent FROM order_stats
-- inferred: tuple[int | None, int, decimal.Decimal | None]

SELECT order_id, label FROM labelled
-- inferred: tuple[int, str | None]

-- Views over views
SELECT name FROM adult_names
-- inferred: tuple[str]

-- CREATE OR REPLACE, materialized views and qualified names
-- The last definition wins, and `public.v` matches `v`.
SELECT id, name FROM public.v
-- inferred: tuple[int, str]

SELECT age, n FROM counts
-- inferred: tuple[int | None, int]

-- pg_dump style views
-- Parenthesised joins and qualified names, as `pg_dump` writes them.
SELECT name, total FROM user_orders
-- inferred: tuple[str, decimal.Decimal]

-- Unresolvable columns stay unknown
-- A column the schema cannot type is unknown, as it is in a CTE; the rest of the
-- view still resolves.
SELECT id, name, next_id, missing_column FROM mixed
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: next_id: int (INT)
-- columns: missing_column: None (None)

SELECT * FROM opaque
-- columns: *: None (None)

-- Syntax the schema reads as queries do
-- `AT LOCAL`, `COLLATION FOR`, SQL/XML and SQL/JSON clauses parse in a view or a column
-- default as they do in a query.
SELECT * FROM local_times
-- inferred: tuple[datetime.datetime, str | None]

SELECT * FROM xml_texts
-- inferred: tuple[str, str]

SELECT * FROM wrapped
-- inferred: tuple[int, typing.Any]
```

## A view column follows its table when a guarantee goes

`schema.sql`:

```sql
CREATE TABLE t (
    a INTEGER NOT NULL,
    b INTEGER NOT NULL,
    c INTEGER,
    d INTEGER,
    CONSTRAINT one CHECK (c IS NOT NULL OR d IS NOT NULL)
);
CREATE TABLE o (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE p (o_id INTEGER NOT NULL CONSTRAINT p_o REFERENCES o);
CREATE TABLE moved (a INTEGER NOT NULL, b INTEGER NOT NULL);
CREATE VIEW v AS SELECT a, b, COALESCE(c, d) AS either, 1 AS one FROM t;
CREATE VIEW nested (x, total) AS SELECT a, count(*) FROM v GROUP BY a;
CREATE VIEW filtered AS SELECT a FROM t WHERE a > 0;
CREATE VIEW twice AS SELECT v.a, t.b FROM t JOIN v ON v.b = t.b;
CREATE VIEW joined AS SELECT o.name FROM p LEFT JOIN o ON o.id = p.o_id;
CREATE VIEW star AS SELECT * FROM moved;
ALTER TABLE t ALTER COLUMN a DROP NOT NULL;
ALTER TABLE t DROP CONSTRAINT one;
ALTER TABLE p DROP CONSTRAINT p_o;
ALTER TABLE moved ADD COLUMN c INTEGER;
ALTER TABLE moved ALTER COLUMN a DROP NOT NULL;
CREATE TABLE renamed (a INTEGER NOT NULL, b INTEGER);
CREATE VIEW near AS SELECT a, 1 AS one FROM renamed;
CREATE VIEW far AS SELECT a, one FROM near;
ALTER TABLE renamed ALTER COLUMN a DROP NOT NULL;
ALTER TABLE renamed RENAME COLUMN b TO c;
CREATE SCHEMA app;
SET search_path = app;
CREATE TABLE t (a INTEGER NOT NULL);
CREATE VIEW inside AS SELECT a FROM t;
CREATE VIEW dropped AS SELECT a FROM t;
SET search_path = public;
DROP VIEW app.dropped;
ALTER TABLE app.t ALTER COLUMN a DROP NOT NULL;
ALTER TABLE app.t RENAME COLUMN a TO b;
```

```sql
SELECT a, b, either, one FROM v
-- inferred: tuple[int | None, int, int | None, int]

SELECT x, total FROM nested
-- inferred: tuple[int | None, int]

SELECT a FROM filtered
-- inferred: tuple[int]

SELECT a, b FROM twice
-- inferred: tuple[int | None, int]

SELECT name FROM joined
-- inferred: tuple[str | None]

SELECT * FROM star
-- inferred: tuple[int | None, int]

SELECT a, one FROM far
-- inferred: tuple[int | None, int]

SELECT a FROM app.inside
-- inferred: tuple[int | None]
```

## A view over a function follows the table the function returns

`schema.sql`:

```sql
CREATE TABLE t (a INTEGER NOT NULL, b INTEGER NOT NULL);
CREATE FUNCTION rows_of_t() RETURNS SETOF t LANGUAGE sql AS 'SELECT * FROM t';
CREATE VIEW v AS SELECT a, b FROM rows_of_t();
CREATE VIEW beside AS SELECT f.a, o.n FROM (VALUES (1)) AS o (n), LATERAL rows_of_t() AS f;
CREATE VIEW nested AS SELECT a, b FROM v;

CREATE FUNCTION rows_of_v() RETURNS SETOF v LANGUAGE sql AS 'SELECT * FROM v';
CREATE VIEW through AS SELECT a, b FROM rows_of_v();
CREATE TABLE other (z INTEGER NOT NULL);
CREATE FUNCTION pick(INTEGER) RETURNS SETOF other LANGUAGE sql AS 'SELECT * FROM other';
CREATE TABLE plain (a INTEGER NOT NULL);
CREATE VIEW mixed AS SELECT plain.a FROM plain, pick(1);
ALTER TABLE other RENAME COLUMN z TO zz;
CREATE FUNCTION pick(TEXT) RETURNS SETOF t LANGUAGE sql AS 'SELECT * FROM t';
ALTER TABLE plain ALTER COLUMN a DROP NOT NULL;

CREATE TABLE same (z INTEGER NOT NULL);
CREATE FUNCTION same(INTEGER) RETURNS SETOF t LANGUAGE sql AS 'SELECT * FROM t';
CREATE VIEW by_name AS SELECT a FROM same(1);
CREATE FUNCTION tabled() RETURNS TABLE (a INTEGER) LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION one() RETURNS INTEGER LANGUAGE sql AS 'SELECT 1';
CREATE VIEW over_others AS SELECT t.a, one, 1 AS n FROM tabled() AS t, one();
CREATE SCHEMA app;
CREATE TABLE app.t (a INTEGER NOT NULL);
CREATE FUNCTION app.rows_of_t() RETURNS SETOF app.t LANGUAGE sql AS 'SELECT * FROM app.t';
CREATE VIEW app.v AS SELECT a FROM app.rows_of_t();
ALTER TABLE t ALTER COLUMN a DROP NOT NULL;
```

```sql
SELECT a, b FROM v
-- inferred: tuple[int | None, int]

SELECT a FROM beside
-- inferred: tuple[int | None]

SELECT a, b FROM nested
-- inferred: tuple[int | None, int]

SELECT a, b FROM through
-- inferred: tuple[int | None, int]

SELECT a FROM mixed
-- inferred: tuple[int | None]

SELECT a FROM by_name
-- inferred: tuple[int | None]

SELECT a, one, n FROM over_others
-- inferred: tuple[int | None, int, int]

SELECT a FROM app.v
-- inferred: tuple[int]
```
