# Column names of subscripts and field access

`schema.sql`:

```sql
CREATE TYPE address AS (street TEXT, zip INTEGER);
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    tags TEXT[] NOT NULL,
    home address
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Subscripts and fields

```sql
-- A subscript keeps the column name, also through a derived table.
SELECT tags[1] FROM (SELECT ARRAY[name] AS tags FROM users) AS t
-- columns: tags: str | None (TEXT)

-- An element has the element type; a slice keeps the array type. A cast keeps the name.
SELECT tags[1], users.tags[2], tags[1:2], tags[1]::TEXT, (tags)[1] FROM users
-- columns: tags: str | None (TEXT)
-- columns: tags: str | None (TEXT)
-- columns: tags: list[str] (ARRAY<TEXT>)
-- columns: tags: str | None (TEXT)
-- columns: tags: str | None (TEXT)

-- PostgreSQL does not track an array's dimensions: `text[][]` is `text[]`, and any
-- subscript yields `text` ([Arrays](https://www.postgresql.org/docs/17/arrays.html)).
SELECT ('{{a,b},{c,d}}'::text[][])[1], ('{{a,b},{c,d}}'::text[][])[1][2]
-- columns: text: str | None (TEXT)
-- columns: text: str | None (TEXT)

-- A slice in any subscript makes every subscript a slice, so the result stays an array.
SELECT ('{{a,b},{c,d}}'::text[][])[1:2][1], ('{{a,b},{c,d}}'::text[][])[1][1:2]
-- columns: text: list[list[str]] | None (ARRAY<ARRAY<TEXT>>)
-- columns: text: list[list[str]] | None (ARRAY<ARRAY<TEXT>>)

-- Field access
-- The field names the column, and a known composite types it.
SELECT (home).street, (users.home).zip FROM users
-- columns: street: str | None (TEXT)
-- columns: zip: int | None (INT)

-- A field after a subscript ends the run of subscripts.
SELECT (ARRAY[home])[1].zip FROM users
-- columns: zip: int | None (INT)

-- Each table is also the composite type of its rows, so `(u).name` reads the column
-- `u.name`.
SELECT (u).id, (u).name, (users).home FROM users AS u, users
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: home: tuple[str | None, int | None] | None (ADDRESS)

-- `(home).*` is a column for each field of the composite, which can be NULL as
-- every field can. A whole row's `(u).*` is `u.*`.
SELECT id, (home).* FROM users
-- columns: id: int (INT)
-- columns: street: str | None (TEXT)
-- columns: zip: int | None (INT)

SELECT (u).* FROM users AS u
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: tags: list[str] (ARRAY<TEXT>)
-- columns: home: tuple[str | None, int | None] | None (ADDRESS)

-- An operator written right after the `)` of a parenthesized expression is not an expansion.
SELECT (id + 1)*2 AS doubled FROM users WHERE (id, name)=(1, 'a') AND (id + 1)>2
-- columns: doubled: int (INT)

-- ARRAY literals resolve a common element type
-- As for `UNION`, PostgreSQL resolves `ARRAY[1.5, 2]` to `numeric[]`; elements of
-- different categories leave the array unknown.
SELECT ARRAY[1, 2], ARRAY[1.5, 2], ARRAY[name, NULL], ARRAY[1, TRUE] FROM users
-- columns: array: list[int] (ARRAY<INT>)
-- columns: array: list[decimal.Decimal] (ARRAY<DECIMAL>)
-- columns: array: list[str] (ARRAY<TEXT>)
-- columns: array: None (None)
```
