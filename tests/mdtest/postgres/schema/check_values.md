# CHECK constraints that limit a column's values

A `CHECK` that lists the values of a text column makes its type a `Literal`; one the
loader cannot read leaves `str`.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## IN limits the values

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status IN ('a', 'b')));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['a', 'b'] | None (TEXT)
```

## = ANY (ARRAY[...]) limits the values

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK ((status)::text = ANY ((ARRAY['a'::text, 'b'::text])::text[])));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['a', 'b'] | None (TEXT)
```

## A repeated IN value is listed once

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status IN ('a', 'b', 'a')));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['a', 'b'] | None (TEXT)
```

## A repeated ARRAY value is listed once

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status = ANY (ARRAY['a', 'a'])));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['a'] | None (TEXT)
```

## An IS NULL arm adds no value

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status = 'a' OR status = 'b' OR status IS NULL));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['a', 'b'] | None (TEXT)
```

## An OR arm sqlty cannot read leaves str

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status = 'a' OR length(status) > 3));
```

```sql
SELECT status FROM t
-- columns: status: str | None (TEXT)
```

## AND keeps the values of the arm it reads

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status IN ('a', 'b', 'c') AND status <> ''));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['a', 'b', 'c'] | None (TEXT)
```

## AND of two lists keeps the values both allow

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status IN ('a', 'b') AND status IN ('b', 'c')));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['b'] | None (TEXT)
```

## NOT IN leaves str

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status NOT IN ('a')));
```

```sql
SELECT status FROM t
-- columns: status: str | None (TEXT)
```

## A comparison cast to boolean limits the values

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (CAST(status = 'a' AS boolean)));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['a'] | None (TEXT)
```

## A qualified column, on either side, limits the values

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK ('a' = t.status));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['a'] | None (TEXT)
```

## A parenthesized IS NULL arm adds no value

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status = 'a' OR (status IS NULL)));
```

```sql
SELECT status FROM t
-- columns: status: typing.Literal['a'] | None (TEXT)
```

## = ANY of a placeholder leaves str

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status = ANY ($1)));
```

```sql
SELECT status FROM t
-- columns: status: str | None (TEXT)
```

## A negated string leaves str

`schema.sql`:

```sql
CREATE TABLE t (status text CHECK (status = -'a'));
```

```sql
SELECT status FROM t
-- columns: status: str | None (TEXT)
```
