---
description: How SQLTy reads column types and nullability from CREATE TABLE statements in a schema dump or migrations snapshot, so queries need no casts.
---

# Schema inference

With a schema file, SQLTy reads column types from `CREATE TABLE` statements,
so queries need no casts. Point it at a schema dump, a migrations snapshot or
a hand-written file.

## Configure a schema

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email VARCHAR(255),
    created_at TIMESTAMP DEFAULT NOW()
);

CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    user_id INTEGER REFERENCES users(id),
    total NUMERIC(10, 2) NOT NULL
);
```

Columns, qualified columns and `SELECT *` are typed from the schema:

```python
users = "--sql\nSELECT id, name, created_at FROM users"
totals = "--sql\nSELECT u.name, o.total FROM users u JOIN orders o ON o.user_id = u.id"
everything = "--sql\nSELECT * FROM orders"
# rewritten: import decimal
# rewritten: users = SQL[tuple[int, str, datetime.datetime | None]]("--sql\nSELECT id, name, created_at FROM users")
# rewritten: totals = SQL[tuple[str, decimal.Decimal]]("--sql\nSELECT u.name, o.total FROM users u JOIN orders o ON o.user_id = u.id")
# rewritten: everything = SQL[tuple[int, int | None, decimal.Decimal]]("--sql\nSELECT * FROM orders")
```

An explicit cast still wins over the schema:

```python
query = "--sql\nSELECT id::TEXT, name FROM users"
# rewritten: query = SQL[tuple[str, str]]("--sql\nSELECT id::TEXT, name FROM users")
```

`sqlty check` warns about `SELECT *` even when it can be typed
([`select-star`](../reference/rules/select-star.md)): the row type changes
whenever the table does. Without a schema, `SELECT *` is an error
([`select-star-no-schema`](../reference/rules/select-star-no-schema.md)).

`email` above has no `NOT NULL`, so it is `str | None`; see [Nullability](#nullability).

## Nullability

A column that can be NULL infers `T | None`. SQLTy only reports what the schema or the
query proves: a column of unknown nullability (a cast with no schema, an unknown
function) stays `T`.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, nick TEXT);
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, total NUMERIC(10, 2));
```

```python
users = "--sql\nSELECT id, name, nick FROM users"
left = "--sql\nSELECT u.id, o.id FROM users u LEFT JOIN orders o ON o.user_id = u.id"
narrowed = "--sql\nSELECT nick FROM users WHERE nick IS NOT NULL"
missing = "--sql\nSELECT id, nick FROM users WHERE nick IS NULL"
total = "--sql\nSELECT count(*), max(total) FROM orders"
# rewritten: import decimal
# rewritten: users = SQL[tuple[int, str, str | None]]("--sql\nSELECT id, name, nick FROM users")
# rewritten: left = SQL[tuple[int, int | None]]("--sql\nSELECT u.id, o.id FROM users u LEFT JOIN orders o ON o.user_id = u.id")
# rewritten: narrowed = SQL[tuple[str]]("--sql\nSELECT nick FROM users WHERE nick IS NOT NULL")
# rewritten: missing = SQL[tuple[int, None]]("--sql\nSELECT id, nick FROM users WHERE nick IS NULL")
# rewritten: total = SQL[tuple[int, decimal.Decimal | None]]("--sql\nSELECT count(*), max(total) FROM orders")
```

What makes a column nullable or not:

- **Schema.** `NOT NULL` and `PRIMARY KEY` columns are non-null; others are nullable. A
  PostgreSQL table constraint `NOT NULL col` added `NOT VALID` makes `col` non-null only after
  `VALIDATE CONSTRAINT`, and `DROP CONSTRAINT` makes it nullable again. In
  SQLite a `PRIMARY KEY` column is non-null only if it is `INTEGER`, `NOT NULL`, or in a
  `WITHOUT ROWID` or `STRICT` table. A `CHECK (x IS NOT NULL)` makes `x` non-null too, and
  `CHECK (num_nonnulls(a, b) = 1)` or `CHECK (a IS NOT NULL OR b IS NOT NULL)` makes
  `COALESCE(a, b)` non-null. A `CHECK` that ties columns to a discriminator, an `OR` of
  `AND`s of `kind = 'card'`, `kind IN (...)` and `col IS [NOT] NULL`, narrows them where a
  `WHERE` or a `CASE` branch picks one of its arms: under `kind = 'card'`, the columns that
  arm requires are non-null, and those it requires to be NULL are `None`. The same `CHECK` written as `CASE kind WHEN 'card' THEN ...
  END`, or with `num_nonnulls(a, b) = 1` and `num_nulls(a, b) = 2` in an arm, narrows too.
  A generated column is as nullable as its expression, unless it reads another generated
  column.
- **Outer joins.** The optional side of `LEFT`, `RIGHT` and `FULL` joins (also nested)
  is nullable. A `LEFT JOIN` from a table to the one its `NOT NULL` foreign key
  references, on exactly the key's columns, always matches. That excludes a `DEFERRABLE`
  key, a key added `NOT VALID` and not validated, a referenced table with row-level
  security, SQLite, and MySQL tables of an engine other than InnoDB. A database that
  skips foreign key checks (PostgreSQL's `session_replication_role = replica`, MySQL's
  `foreign_key_checks = 0`) can break it.
- **Conditions.** `WHERE`, `HAVING` and the `ON` of inner joins narrow what they prove:
  `IS NOT NULL`, comparisons, `IN`, `BETWEEN`, `LIKE`, a strict function such as
  `lower(x) = 'a'`, and the PostgreSQL `?` operator. `OR` narrows a column only by what both
  sides prove, but an expression non-null under each side is non-null: `COALESCE(a, b)` under
  `a IS NOT NULL OR b IS NOT NULL`. The right side of `AND`, `OR` and a `CASE` branch is read under what the left side
  established. A non-null column of an outer-joined table in `WHERE` also drops the
  null-extended rows.
- **Always NULL.** A result column written as `NULL`, or a column a `WHERE` proves NULL
  (`nick IS NULL`), is `None`. A tuple item must say `None`; a class field may keep
  `T | None`, since other queries loading the class may return a value. A `*`, a derived
  table, a view or `CREATE TABLE ... AS` reading such a column keeps its type, and so do a
  `NOT NULL` column and a composite value.
- **Expressions.** Operators and most functions are NULL when an argument is.
  `COALESCE` is nullable only if every argument is. `NULLIF`, JSON accessors, array
  subscripts and a `CASE` without `ELSE` can always be NULL. MySQL and SQLite return
  NULL where PostgreSQL raises an error, so there a division, a math function outside its
  domain (`sqrt(-1)`), and in MySQL a date moved out of range or a cast of a string to a
  date can be NULL too.
- **Aggregates.** `COUNT` is never NULL. Other aggregates are nullable without a plain
  `GROUP BY` (empty input), with `FILTER`, or when the argument is.
- **Arrays.** The nullability of an array's elements is not tracked: a `text[]` column,
  an `ARRAY[...]` and an `array_agg` are `list[str]`, though each can hold NULLs.
- **Subqueries.** A scalar subquery is nullable unless it always returns one row.
- **Set operations.** `UNION` is nullable if either side is, `INTERSECT` if both are,
  `EXCEPT` follows its left side.
- **DML.** `RETURNING` reads the schema like a `SELECT`. A column the statement writes
  with a value that is never NULL is not NULL, and so is one an `INSERT` leaves out for a
  `DEFAULT` that never is, unless a `BEFORE` row trigger can change the row. On PostgreSQL,
  `RETURNING old.*` and `new.*` read the row before and after the change with the table's
  declared nullability; `old` is NULL for a row an `INSERT` adds, `new` for one a `DELETE`
  removes, and either for a `MERGE` that inserts or deletes.
- **Parameters.** A placeholder echoed into a column (`SELECT %(key)s::text`) can be NULL,
  since a caller may bind `None`. In a call to a [marked helper](helpers.md) or a driver
  whose argument for it has a known type other than `None` (a literal, a name bound to
  one, an annotated variable, a constant imported from a checked module), it is not: the
  column, or the JSON member it fills, follows the argument. An annotation is read as row
  types read one, so a type alias or `NewType` of a known type counts as that type, from
  the module or a checked module, imported absolutely or relatively. An annotation that
  excludes `None` is enough: `list[str]`, `Sequence[str]`, `dict[str, int]`, a `Literal`, an
  enum, or a union of these. Where the argument is `None`, optional, `Any`, `object` or of
  unknown type, and in `SQL[T]` strings, it stays nullable. A field of a `SQLTemplate[T]`
  t-string is read like an argument, by `rewrite` too, unless another field changes the SQL
  (`{table:i}`, `{where:q}`).

  A name the module binds more than once, anywhere at module level, or binds in a class
  or function around the argument, is of unknown type, and so is a `NewType` made with a
  `NewType` the module binds again. Importing what a name already holds (in `try` and
  `except`, or another submodule of a package) and the `else` of `if TYPE_CHECKING` do not
  count. A binding counts however it is made: through `global` in another function, by an
  import, `for`, `with`, `def`, `class`, `except`, `match` or `:=` in a function or class
  around the argument, and by a star import, which may bind any name.

!!! note "A checked module is one in the same run"
    A type imported from another module is read only when that module is checked
    too. With `OwnerId = NewType("OwnerId", int)` in `ids.py`, `sqlty check .` reads an
    argument `x: OwnerId` of `app.py` as an `int`; `sqlty check app.py` alone does not
    read `ids.py`, so `x` is of unknown type there and gets no `param-type-mismatch`.
    Check the whole project, `sqlty check .`, to get the same diagnostics for each
    file.

[`nullable-mismatch`](../reference/rules/nullable-mismatch.md) reports a row type field
that is not optional for a nullable column;
[`redundant-optional`](../reference/rules/redundant-optional.md) (off by default) reports
the opposite. See [Row types](row-types.md#nullable-columns).

### Upgrading

Before this release, row types were never `T | None`. Existing `SQL[...]` wrappers over
nullable columns are now `narrow-type` errors, and row types that omit `| None` are
`nullable-mismatch` errors. `sqlty check --fix` updates wrappers in place, and
`sqlty rewrite` writes the new types for unwrapped queries. Add `| None` to the flagged
row type fields, filter the NULLs in the query, or lower the rule while you migrate:

```toml
[tool.sqlty.rules]
nullable-mismatch = "warn"
```

## Literal values

When the values of a column are known and few, its type is a `typing.Literal` of them
instead of `str` or `int`, so a type checker can tell `"paid"` from any other string.
Known values come from:

- **Enums.** `CREATE TYPE ... AS ENUM` (PostgreSQL) and MySQL `ENUM('a', 'b')` columns.
- **`CHECK` constraints.** `CHECK (col IN (...))`, `CHECK (col = 'a' OR col = 'b')` and
  `CHECK (col = ANY (ARRAY[...]))` (also with the casts `pg_dump` writes), on a column or
  the table, in PostgreSQL and SQLite, for `TEXT`, `VARCHAR` and integer columns. A
  `CHECK ... AND ...` contributes the conditions it understands, an `OR` only when every
  arm lists values (`col IS NULL` arms add none).
- **Domains.** `CREATE DOMAIN d AS text CHECK (VALUE IN (...))`; a domain over a domain
  keeps the values both allow, and a cast to the domain has them too.
- **Constants and expressions over them.** `SELECT 'paid'` (a bare integer such as
  `SELECT 1` stays `int`), `CASE` whose branches are all
  constants, `COALESCE(col, 'none')`, `UNION` (the union of the values), `VALUES`, and
  `MIN`, `MAX`, `NULLIF`, `LAG` and `FIRST_VALUE` of a column with values.
- **Views, CTEs and subqueries** carry the values of the columns they select.
- **Conditions** narrow a column's values: after `WHERE status = 'paid'` (or `IN`, in
  `AND` and `OR`, in an inner join's `ON`, or in a `CASE` branch's `WHEN`) `status` is
  `Literal['paid']`. MySQL, whose default collations ignore case, is not narrowed.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN ('pending', 'paid', 'refunded')),
    note TEXT
);
```

```python
orders = "--sql\nSELECT status, note, CASE WHEN id > 1 THEN 'late' ELSE 'early' END AS timing FROM orders"
# rewritten: orders = SQL[tuple[typing.Literal['pending', 'paid', 'refunded'], str | None, typing.Literal['late', 'early']]]("--sql\nSELECT status, note, CASE WHEN id > 1 THEN 'late' ELSE 'early' END AS timing FROM orders")
```

A computed value (arithmetic, `upper(col)`, `col || 'x'`, `SUM`) is the plain `str` or
`int` again, so the values are always a superset of what the query can return. A set of
more than 32 values is not tracked: the column is the plain type. Not tracked either: a
`CHECK` in MySQL (before 8.0.16 it is parsed and ignored), the rows of `CHAR(n)` columns
with a value shorter than `n` (PostgreSQL pads it, but their parameters are checked), columns with a collation that may equate strings
(`COLLATE NOCASE`, any `COLLATE` but `BINARY`, `C` and `POSIX`) and `citext`, and a
`CHECK ... NOT VALID`. In PostgreSQL, `ALTER TABLE ... DROP CONSTRAINT` forgets the values
of the `CHECK` it names, found by the name PostgreSQL gives it, and keeps the others. When
SQLTy cannot tell the name (another dialect, a table that inherits or copies its columns, a
column changed by an `ALTER TABLE`, a `CHECK ... NOT VALID` added), the table's columns lose
their values. A column of a view declared before the `DROP CONSTRAINT` loses its values when they
come from a column that lost some; its constants stay, and an enum column gets all its labels back. `DROP COLUMN` drops each `CHECK` that names the column, as
PostgreSQL does. A MySQL
`ALTER TABLE ... MODIFY` or `CHANGE` makes the table unknown, and an `ALTER DOMAIN` that changes a constraint leaves the domain's
type unknown.

A field annotated `str` (or `int`) still accepts such a column, and `sqlty check` does
not call that annotation stale. A field annotated with a `Literal` is compared with the
values (also for an item of a `SQL[tuple[...]]` wrapper, where `Literal` annotations are
compared as sets, so quotes and order do not matter): [`literal-mismatch`](../reference/rules/literal-mismatch.md) (an error) reports
values the `Literal` misses, and [`redundant-literal`](../reference/rules/redundant-literal.md)
(off by default) values it lists that the column never takes. See
[Row types](row-types.md#literal-columns).

### Upgrading

`sqlty rewrite` and `sqlty check --fix` now write `typing.Literal[...]` where the values
are known: string constants (`SELECT 'paid'`; `SELECT 1` stays `int`), `CASE` over
constants, `CHECK`ed columns and MySQL `ENUM` columns. Existing wrappers that spell `str` or `int` for
those columns stay valid and are not reported; an annotation of a different type is `narrow-type`.
A row type field that is a `Literal` missing values is now a `literal-mismatch` error; add
the values, annotate `str`, or lower the rule while you migrate:

```toml
[tool.sqlty.rules]
literal-mismatch = "warn"
```

## Views

A `CREATE VIEW` (or `CREATE OR REPLACE VIEW`, `CREATE MATERIALIZED VIEW`) in
the schema is a table whose columns are typed from its query. Views are
analyzed in file order, so a view may read the views before it. A column the
schema cannot type, such as one read from a table that is not in the schema,
stays unknown, as in a CTE.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER);
CREATE VIEW adults (user_id, user_name) AS SELECT id, name FROM users WHERE age >= 18;
```

```python
adults = "--sql\nSELECT user_id, user_name FROM adults"
# rewritten: adults = SQL[tuple[int, str]]("--sql\nSELECT user_id, user_name FROM adults")
```

## Set operations

`UNION`, `INTERSECT` and `EXCEPT` type each column across all branches, as
PostgreSQL does: `NULL`, placeholders and columns of unknown type yield to the
other branches, numbers promote to the wider type, arrays resolve by their
elements, and types of different categories leave the column unknown. Names come from the leftmost branch.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE events (amount INTEGER NOT NULL);
CREATE TABLE archived_events (amount BIGINT NOT NULL);
```

```python
totals = "--sql\nSELECT sum(amount) FROM (SELECT amount FROM events UNION ALL SELECT amount FROM archived_events) AS u"
# rewritten: import decimal
# rewritten: totals = SQL[tuple[decimal.Decimal | None]]("--sql\nSELECT sum(amount) FROM (SELECT amount FROM events UNION ALL SELECT amount FROM archived_events) AS u")
```

## Domains and enums

A column typed by a `CREATE DOMAIN` gets the domain's base type; domains over
domains resolve to the innermost base type, and a schema-qualified name
(`app.percent`) matches the unqualified one. A column typed by a
`CREATE TYPE ... AS ENUM` is a `typing.Literal` of the enum's labels, and so is
a cast to the enum (`x::order_status`). `sqlty rewrite` adds `import typing` for
it. The SQL type reported for a column is the domain's base type, or the
enum's own (unqualified, upper-case) name.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE DOMAIN percent AS integer CHECK (VALUE BETWEEN 0 AND 100);
CREATE TYPE order_status AS ENUM ('pending', 'paid');
CREATE TABLE orders (id INTEGER PRIMARY KEY, discount percent, status order_status NOT NULL);
```

```python
orders = "--sql\nSELECT discount, status FROM orders"
# rewritten: orders = SQL[tuple[int | None, typing.Literal['pending', 'paid']]]("--sql\nSELECT discount, status FROM orders")
```

A field annotated `str` still accepts an enum column, and a `Literal[...]` field
is checked against the labels; see [Literal values](#literal-values).

## Migrations, schemas and functions

In PostgreSQL the schema is a catalog that the statements build, not a list of
`CREATE TABLE`s, so a migration history works as a schema file:

- `ALTER TABLE`: add, drop and rename columns, change a column type, set or drop
  `NOT NULL`, rename the table. A change to a table reaches the tables that
  inherit from it or are its partitions. `CASCADE` also drops the foreign keys that
  refer to what goes.
- MySQL's `RENAME TABLE a TO b, c TO d` renames each table in turn.
- `ALTER TYPE ... ADD VALUE` and `RENAME VALUE` change an enum's `Literal`.
- `ALTER TYPE ... ADD`, `DROP`, `ALTER` and `RENAME ATTRIBUTE` change a composite
  type's fields.
- `DROP TABLE`, `VIEW`, `TYPE`, `DOMAIN`, `FUNCTION` and `SCHEMA`.
- `PARTITION OF`, `INHERITS` and `LIKE` give a table its parent's columns. A read of
  the parent without `ONLY` returns the children's rows too, so a column one of them
  lets be `NULL` can be `None`.
- `CREATE TABLE ... AS` gives a table the columns of its query. It has no
  constraints, so they can all be NULL (MySQL keeps `NOT NULL`). An `ALTER TABLE`
  that changes its columns leaves its shape unknown.
- `CREATE FUNCTION ... RETURNS` types calls to the function: a scalar, a
  `SETOF`, or the columns of `RETURNS TABLE (...)` in `FROM`. Overloads are told
  apart by their number of arguments, and a built-in function of the same name
  wins. Any function can return NULL, so a call is nullable, unless the function is
  `STRICT` (`RETURNS NULL ON NULL INPUT`): then it is nullable only when an argument is.
- `CREATE AGGREGATE` types calls to the aggregate by its `STYPE`, or by what its
  `FINALFUNC` returns when the schema defines that function. A call is nullable.
- `pg_catalog` and `information_schema` relations are always known, with their
  PostgreSQL column types and `NOT NULL` columns: `pg_class`, `pg_namespace`,
  `pg_attribute`, `pg_type`, `pg_index`, `pg_constraint`, `pg_enum`, `pg_proc`,
  `pg_attrdef`, `pg_depend`, `pg_shdepend`, `pg_description`, `pg_roles`, `pg_auth_members`, `pg_settings`,
  `pg_stat_activity`, `pg_tables`, `pg_views`, `pg_indexes`, `pg_sequences`, and
  in `information_schema` `schemata`, `tables`, `views`, `columns`, `routines`,
  `key_column_usage` and `table_constraints`. Types follow psycopg 3, which loads only `oid` specially: `oid` is
  `int`, and `name`, `"char"`, `reg*`, `xid`, `int2vector`, `oidvector`,
  `pg_node_tree` and `aclitem` are `str`. Columns of the system views
  (`pg_settings`, `pg_tables`, ..., all of `information_schema`) are nullable. Other `pg_*` relations are not read (see
  [name diagnostics](name-diagnostics.md)).

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, full_name TEXT, legacy TEXT);
ALTER TABLE users DROP COLUMN legacy;
ALTER TABLE users RENAME COLUMN full_name TO name;
ALTER TABLE users ADD COLUMN status status NOT NULL;

CREATE TYPE status AS ENUM ('active', 'banned');
ALTER TYPE status ADD VALUE 'pending' BEFORE 'active';

CREATE FUNCTION user_count() RETURNS bigint STRICT LANGUAGE sql AS 'SELECT count(*) FROM users';
```

The `ALTER TABLE` statements come before the enum they use, and that is fine:
a statement whose dependencies are not defined yet is retried, so files load in
any order.

```python
users = "--sql\nSELECT * FROM users"
total = "--sql\nSELECT user_count()"
# rewritten: users = SQL[tuple[int, str | None, typing.Literal['pending', 'active', 'banned']]]("--sql\nSELECT * FROM users")
# rewritten: total = SQL[tuple[int]]("--sql\nSELECT user_count()")
```

A name written `schema.table` looks in that schema. A bare name follows the
`search_path` only: `pg_catalog`, then the schemas of the `SET search_path` in
effect at the end of the file (`public` when there is none). A table in a schema
off the path is not found by its bare name, even when no other schema defines it:
with `CREATE TABLE app.users (...)` and no `SET search_path`, `FROM users` is an
`unknown-table` and `FROM app.users` works. This holds for tables, views, types
and functions alike.

Names follow PostgreSQL's case rules. An unquoted identifier folds to lower
case; a quoted one keeps its case. With `users(id int)`, `SELECT "ID" FROM users`
names an unknown column, and `"Users"` and `users` are different tables. A column
declared as `"userId"` is read as `"userId"`, not `userId`. `AS Foo` names an
output column `foo`; `AS "Foo"` names it `Foo`. Table aliases and qualifiers are
compared without case. MySQL and SQLite compare every name without case,
whatever the quoting, and have no `search_path`.

Every table has the system columns `ctid` (`tid`), `xmin` and `xmax` (`xid`),
`cmin` and `cmax` (`cid`) and `tableoid` (`oid`). Drivers return `tid`, `xid`
and `cid` as `str`, and `oid` as `int`. A user table has no `oid` column since
PostgreSQL 12 unless it declares one, so `SELECT oid FROM users` is an
`unknown-column`. A built-in function may be written `pg_catalog.lower(x)`.

As in PostgreSQL, `pg_catalog` is searched first, so a user table named like a
system relation (`CREATE TABLE pg_class (...)`) is reached as `public.pg_class`;
a bare `pg_class` is the system one. Other `pg_*` names, such as `pg_orders`,
are ordinary tables in every dialect.

SQLTy does not guess where it cannot follow. A table changed by a statement it
cannot read (for instance `ALTER TABLE ... SET SCHEMA`), or built from a table
the schema never defines (`LIKE`, `INHERITS`, `PARTITION OF`), has an unknown
shape: its columns get no type, and `SELECT *` over it is left alone.
Actions that cannot change columns (constraints, storage options, ownership,
triggers, partitions, tablespaces) never do this. `sqlty check` warns about each
table or type it had to leave unknown, and about each statement it cannot read that
would set a key, a check, `NOT NULL`, a default or a type: such a statement is
ignored, so the columns keep what the earlier statements gave them.
In PostgreSQL, `ALTER VIEW ... RENAME TO` is followed. Other `ALTER VIEW` actions,
`DROP ... CASCADE` of dependent views and `ALTER SCHEMA ... RENAME` are not. Views are analyzed against the
tables as they are where the view is created.

Limits keep a hostile or generated schema from taking minutes or all memory. A
table, view or function result of over 4,096 columns (MySQL's maximum, above
PostgreSQL's 1,600) has an unknown shape, and so does a query result that wide; a
`*` over more than 64 tables joined with `USING` or `NATURAL` (SQLite's limit) is
not expanded. Copies of columns (`LIKE`, `INHERITS`, views) may take the schema
past what it spells out by about two million columns; a relation past that is left
unknown. A schema that keeps rewriting wide tables (each `ALTER` or index reads all
the table's columns again) is read only up to about four million column updates
beyond that. `sqlty check` warns `Schema is too large to load` and names what it
ignored. Tables built from tables defined further down are followed for about a
thousand levels; deeper ones have an unknown shape.

MySQL and SQLite follow `ALTER TABLE` (`ADD`, `DROP` and `RENAME COLUMN`,
`RENAME TO`, MySQL's `MODIFY` and `CHANGE` with `FIRST` / `AFTER`) and `DROP`
too; other dialects read `CREATE` statements only. A MySQL `MODIFY` or `CHANGE`
replaces the whole column definition, `NOT NULL` and `ENUM` labels included.

### Extensions

`CREATE EXTENSION hstore` makes the functions of `hstore` known: `akeys(tags)` is a
`list[str]`, strict functions are nullable only when an argument is, and a call
qualified with the extension's schema (`ext.akeys(tags)`) is the same function. Without
the statement, `unknown-function` names the extension the call needs. `DROP EXTENSION`
and `DROP SCHEMA ... CASCADE` remove it again. An `hstore` value is
`dict[str, str | None]`, as psycopg's `register_hstore` loads it, and its operators
(`->`, `?`, `@>`, `||`, ...) are typed whatever the schema says; `[tool.sqlty.types]`
changes the Python type (`HSTORE = "str"` without the adapter). `pg_trgm` (`similarity`,
`%`, `<->`), `fuzzystrmatch` (`levenshtein`, `soundex`, ...) and `pgcrypto` (`crypt`,
`gen_salt`, `pgp_sym_encrypt`, ...), `ltree` (`subpath`, `nlevel`, `lca`, `@>`, `||`, ...)
and `intarray` (`icount`, `sort`, `uniq`, `&`, `|`, ...) are known the same way; an
`ltree`, `lquery`, `ltxtquery` or `query_int` value is a `str`. pgvector (`CREATE EXTENSION
vector`) brings `l2_distance`, `cosine_distance`, `vector_dims`, ...; a `vector`, `halfvec`
or `sparsevec` is the `str` psycopg returns (with pgvector-python 0.5's `register_vector`,
set `VECTOR = "pgvector.Vector"`, `HALFVEC = "pgvector.HalfVector"` and
`SPARSEVEC = "pgvector.SparseVector"` in `[tool.sqlty.types]`), and `<->`, `<#>`, `<=>` and
`<+>` give a `float`. PostGIS (`CREATE EXTENSION postgis`) brings `ST_Area`, `ST_Distance`,
`ST_Intersects`, `ST_Buffer`, `ST_AsText`, `ST_Extent`, ...; a `geometry`, `geography`,
`box2d` or `box3d` is the `str` psycopg returns (with `register_shapely`, set
`GEOMETRY = "shapely.geometry.base.BaseGeometry"`), a function with a geography overload
returns a geography for a geography argument, and `&&`, `~` and `@` give a `bool`, `<->` a
`float`. Other extensions keep their functions unknown.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE EXTENSION hstore;
CREATE TABLE items (id INTEGER PRIMARY KEY, tags hstore NOT NULL);
```

```python
keys = "--sql\nSELECT akeys(tags), tags -> 'color' FROM items"
# rewritten: keys = SQL[tuple[list[str], str | None]]("--sql\nSELECT akeys(tags), tags -> 'color' FROM items")
```

## Where the schema comes from

`sqlty rewrite` and `sqlty check` use, in order:

1. `--schema PATH` on the command line, relative to the current directory.
2. `schema` in `sqlty.toml` or `[tool.sqlty]`, relative to the directory of that file.

Each file uses the nearest `sqlty.toml`, or `pyproject.toml` with a `[tool.sqlty]`
table, above it. A schema file that does not exist is reported as a warning and
inference continues without it.

The [magic codec](magic-codec.md) never uses a schema.

## Dialects

The Python type of each SQL type, per dialect, is listed in
[Type mapping](../reference/types.md).

The dialect decides how queries and the schema are parsed: `postgres` (default),
`sqlite`, `mysql`, or another [dialect](../reference/engine.md#dialects) on a
best-effort basis. Set it with `dialect` in `[tool.sqlty]` or `--dialect` on the
command line, which overrides `pyproject.toml`.

### SQLite

SQLite has no `::` casts; use `CAST(x AS TYPE)` or a schema.

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    score REAL,
    attachment BLOB,
    created_at TIMESTAMP
);
```

```python
notes = "--sql\nSELECT id, title, score, attachment, created_at FROM notes"
stats = "--sql\nSELECT COUNT(*) AS n, MAX(score), CAST(id AS TEXT) FROM notes"
# rewritten: notes = SQL[tuple[int, str, float | None, bytes | None, str | None]]("--sql\nSELECT id, title, score, attachment, created_at FROM notes")
# rewritten: stats = SQL[tuple[int, float | None, str]]("--sql\nSELECT COUNT(*) AS n, MAX(score), CAST(id AS TEXT) FROM notes")
```

#### Free-form type names

SQLite accepts any type name, `UNSIGNED BIG INT` or `VARYING CHARACTER(255)`
included, and derives the column's
[type affinity](https://www.sqlite.org/datatype3.html#determination_of_column_affinity)
from it. SQLTy does the same for a name it has no mapping for: one containing
`INT` is `int`; `CHAR`, `CLOB` or `TEXT` is `str`; `BLOB` is `bytes`; `REAL`,
`FLOA` or `DOUB` is `float`; any other is `NUMERIC` (`float`). A column with no
type, or `ANY`, can hold any value and is not typed.

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE legacy (id UNSIGNED BIG INT NOT NULL, code VARYING CHARACTER(10), price MONEYISH, raw);
```

```python
legacy = "--sql\nSELECT id, code, price FROM legacy"
# rewritten: legacy = SQL[tuple[int, str | None, float | None]]("--sql\nSELECT id, code, price FROM legacy")
```

#### Virtual tables

`CREATE VIRTUAL TABLE` is read for the `fts3`, `fts4`, `fts5`, `rtree` and
`rtree_i32` modules. An FTS column can hold any value and is not typed; the
`rank` of `fts5` is a `float | None` left out of `*`. The id and coordinates of an
`rtree` table are never NULL: the id is `int`, the coordinates `float` (`int`
for `rtree_i32`). The columns of a table of another module are unknown, and
`sqlty check` says so.

### MySQL

MySQL schemas may quote identifiers with backticks and use `UNSIGNED`,
`ENUM`, `SET` and `JSON` columns. A `SET` is `str`: PyMySQL returns its members
as one comma-separated string.

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE `orders` (
    `id` INT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    `total` DECIMAL(10, 2),
    `paid` TINYINT(1),
    `status` ENUM('new', 'paid'),
    `tags` SET('gift', 'rush'),
    `meta` JSON,
    `created_at` DATETIME
);
```

```python
orders = "-- sql\nSELECT `id`, total, paid, status, meta, created_at FROM `orders`"
with_set = "-- sql\nSELECT `id`, tags FROM `orders`"
casts = "-- sql\nSELECT CAST(total AS SIGNED), CAST(id AS CHAR) FROM orders"
# rewritten: import decimal
# rewritten: orders = SQL[tuple[int, decimal.Decimal | None, int | None, typing.Literal['new', 'paid'] | None, typing.Any, datetime.datetime | None]]("-- sql\nSELECT `id`, total, paid, status, meta, created_at FROM `orders`")
# rewritten: with_set = SQL[tuple[int, str | None]]("-- sql\nSELECT `id`, tags FROM `orders`")
# rewritten: casts = SQL[tuple[int | None, str]]("-- sql\nSELECT CAST(total AS SIGNED), CAST(id AS CHAR) FROM orders")
```

`TINYINT(1)` is an `int`, not a `bool`. See the
[dialect notes](writing-queries.md#dialect-notes) for MySQL-specific types.

!!! warning "MySQL servers reject `--sql` queries"
    The marker line is part of the query: `SQL[T]` is a `str`, and PyMySQL
    and mysqlclient send it to the server unchanged. MySQL and MariaDB read
    `--` as a comment only when whitespace follows it, so `--sql\nSELECT ...`
    fails at runtime with a syntax error (1064). Write `-- sql\nSELECT ...`:
    `sqlty check` reports [`mysql-sql-marker`](../reference/rules/mysql-sql-marker.md)
    and `sqlty check --fix` changes it. Placeholders (`%s`, `%(name)s`) are
    inferred in every dialect; see [Engine](../reference/engine.md#placeholders).

## Example projects

- [`examples/02_schema_inference/`](https://github.com/jirikuncar/sqlty/tree/main/examples/02_schema_inference):
  schema passed with `--schema`.
- [`examples/03_pyproject_config/`](https://github.com/jirikuncar/sqlty/tree/main/examples/03_pyproject_config):
  schema, dialect and rules in `pyproject.toml`.
