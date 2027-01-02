# ALTER TABLE in the schema

The schema is a catalog, not a list of `CREATE TABLE` statements: `ALTER TABLE`
changes the columns a table has, so a migration history works as a schema file.

`schema.sql`:

```sql
CREATE TABLE add_col (id INTEGER PRIMARY KEY, name TEXT);
ALTER TABLE add_col ADD COLUMN age INTEGER NOT NULL;
ALTER TABLE add_col ADD COLUMN IF NOT EXISTS created_at TIMESTAMPTZ, ADD COLUMN IF NOT EXISTS name TEXT;

CREATE TABLE drop_col (id INTEGER PRIMARY KEY, name TEXT, legacy TEXT);
ALTER TABLE drop_col DROP COLUMN legacy;
ALTER TABLE drop_col DROP COLUMN IF EXISTS never_existed;

CREATE TABLE rename_col (id INTEGER PRIMARY KEY, full_name TEXT);
ALTER TABLE rename_col RENAME COLUMN full_name TO name;

CREATE TABLE events (id INTEGER, payload TEXT, at TIMESTAMP);
ALTER TABLE events ALTER COLUMN id TYPE BIGINT, ALTER COLUMN at SET DATA TYPE TIMESTAMPTZ;
ALTER TABLE events ALTER COLUMN payload TYPE JSONB USING payload::jsonb;

CREATE TABLE nullability (id INTEGER, name TEXT NOT NULL, age INTEGER);
ALTER TABLE nullability ALTER COLUMN id SET NOT NULL;
ALTER TABLE nullability ALTER COLUMN name DROP NOT NULL;
ALTER TABLE nullability ALTER COLUMN age SET DEFAULT 0;

CREATE TABLE accounts (id INTEGER, balance NUMERIC(10, 2));
ALTER TABLE accounts RENAME TO wallets;

CREATE TABLE only_t (id INTEGER);
ALTER TABLE IF EXISTS ONLY nothing ADD COLUMN x INTEGER;
ALTER TABLE ONLY only_t ADD COLUMN y TEXT;

CREATE TABLE constrained (id INTEGER, email TEXT);
ALTER TABLE constrained ADD CONSTRAINT constrained_pk PRIMARY KEY (id);
ALTER TABLE constrained ADD CONSTRAINT constrained_email UNIQUE (email);
ALTER TABLE constrained DROP CONSTRAINT constrained_email;
ALTER TABLE constrained OWNER TO app;
ALTER TABLE constrained ENABLE ROW LEVEL SECURITY;

CREATE TABLE base (id INTEGER, name TEXT);
CREATE VIEW names AS SELECT * FROM base;
ALTER TABLE base ADD COLUMN age INTEGER;

CREATE TABLE people (id INTEGER, name TEXT, email TEXT, nick TEXT, CONSTRAINT people_id_nn NOT NULL id);
ALTER TABLE people ADD CONSTRAINT people_name_nn NOT NULL name NOT VALID;
ALTER TABLE people ADD CONSTRAINT people_email_nn NOT NULL email NOT VALID;
ALTER TABLE people VALIDATE CONSTRAINT people_email_nn;
ALTER TABLE people ADD NOT NULL nick;
ALTER TABLE people DROP CONSTRAINT people_nick_not_null;
```

## Columns

`ADD COLUMN`, with `IF NOT EXISTS`:

```sql
SELECT * FROM add_col
-- inferred: tuple[int, str | None, int, datetime.datetime | None]

-- `DROP COLUMN`, with `IF EXISTS`:
SELECT * FROM drop_col
-- inferred: tuple[int, str | None]
```

`RENAME COLUMN`:

```sql
SELECT id, name FROM rename_col
-- inferred: tuple[int, str | None]
```

`ALTER COLUMN TYPE`, with `USING`:

```sql
SELECT * FROM events
-- inferred: tuple[int | None, typing.Any, datetime.datetime | None]

-- `SET` and `DROP NOT NULL` are kept in the catalog, but do not change an inferred type yet, and
-- `SET DEFAULT` changes nothing:
SELECT * FROM nullability
-- inferred: tuple[int, str | None, int | None]
```

## Tables

`RENAME TO` moves the table:

```sql
SELECT id, balance FROM wallets
-- inferred: tuple[int | None, decimal.Decimal | None]

-- `ONLY` is read through, and `ALTER TABLE IF EXISTS` on a table the schema does not define is
-- skipped:
SELECT * FROM only_t
-- inferred: tuple[int | None, str | None]

-- Constraints and ownership change no column:
SELECT * FROM constrained
-- inferred: tuple[int, str | None]

-- A view reads the table as it was when the view was created:
SELECT * FROM names
-- inferred: tuple[int | None, str | None]
```

## NOT NULL constraints

A table-level `NOT NULL` constraint makes its column non-null. One added `NOT VALID`
checks new rows only, so the rows already there can still be NULL until
`VALIDATE CONSTRAINT`. `DROP CONSTRAINT` makes the column nullable again; an unnamed
constraint is named `<table>_<column>_not_null`:

```sql
SELECT * FROM people
-- inferred: tuple[int, str | None, str, str | None]
```

## `DROP COLUMN` drops the checks that name the column

`schema.sql`:

```sql
CREATE TABLE t (
    n INTEGER,
    s TEXT NOT NULL,
    k TEXT NOT NULL CHECK (k IN ('x', 'y')),
    inline TEXT NOT NULL CHECK (inline IN ('i', 'j') AND n > 0),
    a INTEGER,
    b INTEGER,
    c INTEGER,
    CONSTRAINT both CHECK (s IN ('a', 'b') AND t.n > 0),
    CHECK (a IS NOT NULL OR b IS NOT NULL),
    CHECK (b IS NOT NULL OR c IS NOT NULL OR n > 0)
);
CREATE TABLE renamed (n INTEGER, s TEXT NOT NULL, k TEXT NOT NULL CHECK (k IN ('x', 'y')),
    CHECK (s IN ('a', 'b') AND n > 0));
CREATE TABLE twin (LIKE renamed INCLUDING ALL);
CREATE TABLE copy (LIKE renamed, CHECK ((k = 'x' AND n = 1) OR (k = 'y' AND n IS NULL)));
CREATE TABLE added (n INTEGER);
ALTER TABLE added ADD COLUMN s TEXT NOT NULL CHECK (s IN ('a', 'b') AND n > 0);
ALTER TABLE added ADD COLUMN k TEXT NOT NULL CHECK (k IN ('x', 'y'));
ALTER TABLE added DROP COLUMN n;
ALTER TABLE copy RENAME COLUMN k TO kind;
CREATE VIEW v AS SELECT s, k FROM t;
ALTER TABLE t DROP COLUMN n;
ALTER TABLE renamed RENAME COLUMN n TO m;
ALTER TABLE renamed RENAME COLUMN k TO kind;
ALTER TABLE renamed DROP COLUMN m;
ALTER TABLE twin DROP COLUMN n;
```

```sql
SELECT s, k, inline, COALESCE(a, b) AS either FROM t
-- columns: s: str (TEXT)
-- columns: k: typing.Literal['x', 'y'] (TEXT)
-- columns: inline: str (TEXT)
-- columns: either: int (INT)

SELECT s, k FROM v
-- columns: s: str (TEXT)
-- columns: k: typing.Literal['x', 'y'] (TEXT)

SELECT s, kind FROM renamed
-- columns: s: str (TEXT)
-- columns: kind: typing.Literal['x', 'y'] (TEXT)

SELECT s, k FROM added
-- columns: s: str (TEXT)
-- columns: k: typing.Literal['x', 'y'] (TEXT)

SELECT n FROM copy WHERE kind = 'x'
-- columns: n: int | None (INT)

SELECT s, k FROM twin
-- columns: s: str (TEXT)
-- columns: k: str (TEXT)
```

## `DROP COLUMN` keeps the checks that do not name the column

`(c).n` reads a field of `c`, not the column `n`.

`schema.sql`:

```sql
CREATE TYPE pair AS (n INTEGER, m INTEGER);
CREATE TABLE fields (c pair, l INTEGER[], n INTEGER,
    s TEXT NOT NULL CHECK ((c).n > 0 AND l[1] > 0 AND s IN ('a', 'b')));
CREATE TABLE t (n INTEGER, k TEXT NOT NULL, j TEXT NOT NULL CHECK (j IN ('p', 'q')),
    CHECK ((k = 'x' AND n IS NOT NULL) OR (k = 'y' AND n IS NULL)));
CREATE VIEW v AS SELECT j, k FROM t;
ALTER TABLE fields DROP COLUMN n;
ALTER TABLE t DROP COLUMN n;
CREATE TABLE whole (n INTEGER, s TEXT NOT NULL, CHECK ((whole).n > 0 AND s IN ('a', 'b')));
ALTER TABLE whole DROP COLUMN n;
CREATE TABLE reused (s TEXT NOT NULL, n INTEGER, CHECK (n > 0 AND s <> ''));
ALTER TABLE reused DROP COLUMN n;
ALTER TABLE reused ADD COLUMN n INTEGER, ADD CHECK (n > 0 AND s IN ('a', 'b'));
ALTER TABLE reused DROP CONSTRAINT reused_check;
```

```sql
SELECT s FROM whole
-- columns: s: str (TEXT)

SELECT s FROM reused
-- columns: s: str (TEXT)

SELECT s FROM fields
-- columns: s: typing.Literal['a', 'b'] (TEXT)

SELECT j, k FROM v
-- columns: j: typing.Literal['p', 'q'] (TEXT)
-- columns: k: str (TEXT)
```

## An action SQLTy cannot read does not hide the others

`schema.sql`:

```sql
CREATE TABLE t (
    id INTEGER NOT NULL,
    price NUMERIC(10, 2) NOT NULL,
    s TEXT NOT NULL CONSTRAINT s_values CHECK (s IN ('a', 'b'))
);
ALTER TABLE ONLY t
    DROP CONSTRAINT s_values,
    ALTER COLUMN id SET STATISTICS 5,
    ALTER COLUMN price TYPE NUMERIC(12, 2),
    ALTER COLUMN id DROP NOT NULL;
CREATE TABLE replaced (id INTEGER, s TEXT);
ALTER TABLE replaced ALTER COLUMN id SET STATISTICS 5, ADD COLUMN s INTEGER, DROP COLUMN s;
```

```sql
SELECT id, price, s FROM t
-- columns: id: int | None (INT)
-- columns: price: decimal.Decimal (DECIMAL(12, 2))
-- columns: s: str (TEXT)

SELECT id, s FROM replaced
-- columns: id: int | None (INT)
-- columns: s: int | None (INT)
```

## A foreign key goes with the key it refers to

`CASCADE` drops the foreign keys of other tables, and creating the key again does not bring them
back ([ALTER TABLE](https://www.postgresql.org/docs/17/sql-altertable.html)).

`schema.sql`:

```sql
CREATE TABLE pk (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE to_pk (id INTEGER NOT NULL REFERENCES pk);
CREATE VIEW v AS SELECT pk.n FROM to_pk LEFT JOIN pk ON pk.id = to_pk.id;
ALTER TABLE pk DROP CONSTRAINT pk_pkey CASCADE, ADD PRIMARY KEY (id);

CREATE TABLE uniq (id INTEGER CONSTRAINT one UNIQUE, k INTEGER CONSTRAINT two UNIQUE, n INTEGER NOT NULL);
CREATE TABLE to_one (id INTEGER NOT NULL REFERENCES uniq (id));
CREATE TABLE to_two (k INTEGER NOT NULL REFERENCES uniq (k));
ALTER TABLE uniq DROP CONSTRAINT one CASCADE;

CREATE TABLE plain (id INTEGER UNIQUE, n INTEGER NOT NULL);
CREATE TABLE to_plain (id INTEGER NOT NULL REFERENCES plain (id));
ALTER TABLE plain DROP CONSTRAINT plain_id_key CASCADE;

CREATE TABLE own (id INTEGER CONSTRAINT own_name PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE to_own (id INTEGER NOT NULL REFERENCES own);
ALTER TABLE own DROP CONSTRAINT own_name CASCADE;

CREATE TABLE indexed (id INTEGER NOT NULL, n INTEGER NOT NULL);
CREATE UNIQUE INDEX indexed_id ON indexed (id);
CREATE TABLE to_indexed (id INTEGER NOT NULL REFERENCES indexed (id));
DROP INDEX indexed_id CASCADE;

CREATE TABLE col (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE to_col (id INTEGER NOT NULL REFERENCES col);
ALTER TABLE col DROP COLUMN id CASCADE;
ALTER TABLE col ADD COLUMN id INTEGER PRIMARY KEY;

CREATE TABLE tab (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE to_tab (id INTEGER NOT NULL REFERENCES tab);
DROP TABLE tab CASCADE;
CREATE TABLE tab (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE to_new_tab (id INTEGER NOT NULL REFERENCES tab);

CREATE TABLE swapped (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE to_swapped (id INTEGER NOT NULL REFERENCES swapped);
ALTER TABLE swapped RENAME TO before;
CREATE TABLE swapped (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);

CREATE SCHEMA app;
CREATE TABLE app.t (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE to_app (id INTEGER NOT NULL REFERENCES app.t);
DROP SCHEMA app CASCADE;
CREATE SCHEMA app;
CREATE TABLE app.t (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);

CREATE TABLE kept (id INTEGER PRIMARY KEY, n INTEGER NOT NULL CONSTRAINT small CHECK (n < 9), m INTEGER);
CREATE TABLE to_kept (id INTEGER NOT NULL REFERENCES kept);
ALTER TABLE kept DROP CONSTRAINT small CASCADE;
ALTER TABLE kept DROP COLUMN m CASCADE;

CREATE TABLE relabeled (id INTEGER CONSTRAINT one_id UNIQUE, n INTEGER NOT NULL);
CREATE TABLE to_relabeled (id INTEGER NOT NULL REFERENCES relabeled (id));
ALTER TABLE relabeled RENAME CONSTRAINT one_id TO uno;
ALTER TABLE relabeled DROP CONSTRAINT uno CASCADE;

CREATE TABLE widened (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE to_widened (id INTEGER NOT NULL REFERENCES widened);
ALTER TABLE widened RENAME COLUMN id TO old_id;
ALTER TABLE widened ADD COLUMN id BIGINT;
ALTER TABLE widened DROP CONSTRAINT widened_pkey CASCADE;
ALTER TABLE widened ADD PRIMARY KEY (id);

CREATE TABLE extra (id INTEGER PRIMARY KEY, up INTEGER REFERENCES kept, n INTEGER NOT NULL);
CREATE INDEX extra_id ON extra (id);
CREATE TABLE to_extra (id INTEGER NOT NULL REFERENCES extra);
DROP INDEX extra_id CASCADE;
ALTER TABLE extra DROP CONSTRAINT extra_up_fkey CASCADE;

CREATE TABLE tree (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
ALTER TABLE tree DROP CONSTRAINT tree_pkey CASCADE, ADD PRIMARY KEY (id),
    ADD COLUMN up INTEGER NOT NULL REFERENCES tree (id);

CREATE TABLE base (id INTEGER PRIMARY KEY, n INTEGER NOT NULL);
CREATE TABLE derived (PRIMARY KEY (id)) INHERITS (base);
CREATE TABLE to_derived (id INTEGER NOT NULL REFERENCES derived);
ALTER TABLE base DROP CONSTRAINT base_pkey CASCADE;

CREATE TABLE ranged (id INTEGER PRIMARY KEY, n INTEGER NOT NULL) PARTITION BY RANGE (id);
CREATE TABLE ranged_1 PARTITION OF ranged FOR VALUES FROM (1) TO (9);
CREATE TABLE to_ranged (id INTEGER NOT NULL REFERENCES ranged_1 (id));
ALTER TABLE ranged DROP CONSTRAINT ranged_pkey CASCADE;

CREATE TABLE rekeyed (id INTEGER PRIMARY KEY, k INTEGER NOT NULL, n INTEGER NOT NULL);
ALTER TABLE rekeyed DROP CONSTRAINT rekeyed_pkey;
ALTER TABLE rekeyed ADD PRIMARY KEY (k);
CREATE TABLE to_rekeyed (k INTEGER NOT NULL REFERENCES rekeyed (k));
ALTER TABLE rekeyed DROP CONSTRAINT rekeyed_pkey CASCADE;
ALTER TABLE rekeyed ADD COLUMN serial INTEGER PRIMARY KEY;
```

```sql
SELECT r.n FROM to_pk LEFT JOIN pk AS r ON r.id = to_pk.id
-- inferred: tuple[int | None]

SELECT n FROM v
-- inferred: tuple[int | None]

SELECT r.n FROM to_one LEFT JOIN uniq AS r ON r.id = to_one.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_plain LEFT JOIN plain AS r ON r.id = to_plain.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_own LEFT JOIN own AS r ON r.id = to_own.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_indexed LEFT JOIN indexed AS r ON r.id = to_indexed.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_col LEFT JOIN col AS r ON r.id = to_col.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_tab LEFT JOIN tab AS r ON r.id = to_tab.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_swapped LEFT JOIN swapped AS r ON r.id = to_swapped.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_app LEFT JOIN app.t AS r ON r.id = to_app.id
-- inferred: tuple[int | None]

-- These keys are still there:
SELECT r.n FROM to_two LEFT JOIN uniq AS r ON r.k = to_two.k
-- inferred: tuple[int]

SELECT r.n FROM to_new_tab LEFT JOIN tab AS r ON r.id = to_new_tab.id
-- inferred: tuple[int]

SELECT r.n FROM to_kept LEFT JOIN kept AS r ON r.id = to_kept.id
-- inferred: tuple[int]

SELECT r.n FROM to_extra LEFT JOIN extra AS r ON r.id = to_extra.id
-- inferred: tuple[int]

SELECT r.n FROM tree LEFT JOIN tree AS r ON r.id = tree.up
-- inferred: tuple[int]

SELECT r.n FROM to_derived LEFT JOIN derived AS r ON r.id = to_derived.id
-- inferred: tuple[int]

-- A renamed key or column takes its foreign keys along when it goes:
SELECT r.n FROM to_relabeled LEFT JOIN relabeled AS r ON r.id = to_relabeled.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_widened LEFT JOIN widened AS r ON r.id = to_widened.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_ranged LEFT JOIN ranged_1 AS r ON r.id = to_ranged.id
-- inferred: tuple[int | None]

SELECT r.n FROM to_rekeyed LEFT JOIN rekeyed AS r ON r.k = to_rekeyed.k
-- inferred: tuple[int | None]
```
