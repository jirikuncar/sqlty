# DuckDB generic functions

DuckDB types a list, map or struct function from the types of its arguments. sqlty types
it the same way, as `DESCRIBE` in DuckDB 2.0 does.

```toml
[tool.sqlty]
dialect = "duckdb"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (
    l INTEGER[] NOT NULL, n INTEGER[], v VARCHAR[] NOT NULL,
    st STRUCT(a INT, b STRUCT(c VARCHAR)) NOT NULL, m MAP(VARCHAR, INT) NOT NULL,
    x DOUBLE NOT NULL, name VARCHAR NOT NULL, note VARCHAR, made TIMESTAMP NOT NULL, seen TIMESTAMP
);
CREATE TABLE w (l INTEGER[] NOT NULL, pairs INTEGER[2][] NOT NULL);
CREATE TABLE u ("user" INT NOT NULL, current_user INT NOT NULL);
```

## Lists

```sql
-- The argument's type: reordered, sliced or filtered lists.
SELECT list_reverse(l) AS r, array_reverse(v) AS ar, list_sort(v) AS s, list_distinct(l) AS d, list_slice(l, 1, 2) AS sl FROM t
-- columns: r: list[int] (ARRAY<INT>)
-- columns: ar: list[str] (ARRAY<VARCHAR>)
-- columns: s: list[str] (ARRAY<VARCHAR>)
-- columns: d: list[int] (ARRAY<INT>)
-- columns: sl: list[int] (ARRAY<INT>)

-- A NULL list gives NULL.
SELECT list_reverse(n) AS r, len(n) AS ln FROM t
-- columns: r: list[int] | None (ARRAY<INT>)
-- columns: ln: int | None (BIGINT)

-- A string slice stays a string.
SELECT array_slice('abc', 1, 2) AS s
-- columns: s: str (TEXT)

-- A fixed type.
SELECT list_contains(l, 1) AS c, array_contains(l, 1) AS ac, len(l) AS n, array_length(l) AS al, list_grade_up(l) AS g FROM t
-- columns: c: bool (BOOLEAN)
-- columns: ac: bool (BOOLEAN)
-- columns: n: int (BIGINT)
-- columns: al: int (BIGINT)
-- columns: g: list[int] (ARRAY<BIGINT>)

-- A NULL argument gives NULL.
SELECT list_contains(l, NULL) AS c FROM t
-- columns: c: bool | None (BOOLEAN)

-- An element may be missing.
SELECT list_element(l, 1) AS e, list_position(l, 1) AS p FROM t
-- columns: e: int | None (INT)
-- columns: p: int | None (INT)

-- An empty list has no largest element.
SELECT list_max(l) AS mx, list_min(v) AS mn FROM t
-- columns: mx: int | None (INT)
-- columns: mn: str | None (VARCHAR)

-- A list of the arguments' common type, as a list literal has it, and a flattened list.
SELECT list_value(1, 2) AS lv, list_value(1, 2.5) AS lm, flatten([l]) AS f FROM t
-- columns: lv: list[int] (ARRAY<INT>)
-- columns: lm: list[decimal.Decimal] (ARRAY<DECIMAL>)
-- columns: f: list[int] (ARRAY<INT>)

-- An added value widens the list, as DuckDB widens it.
SELECT list_append(l, 1) AS a, list_append(l, x) AS ax, list_prepend(x, l) AS p FROM t
-- columns: a: list[int] (ARRAY<INT>)
-- columns: ax: list[float] (ARRAY<DOUBLE>)
-- columns: p: list[float] (ARRAY<DOUBLE>)

-- A NULL list counts as an empty one when values are added to it, not when it is searched.
SELECT list_append(n, 1) AS a, list_concat(n, l) AS c, list_intersect(n, l) AS i FROM t
-- columns: a: list[int] (ARRAY<INT>)
-- columns: c: list[int] (ARRAY<INT>)
-- columns: i: list[int] | None (ARRAY<INT>)
```

## A slice of a fixed-size array is a list

```sql
SELECT CAST([1, 2, 3] AS INTEGER[3])[1:2] AS s, l[1:2] AS ls, name[1:2] AS n FROM t
-- columns: s: list[int] (ARRAY<INT>)
-- columns: ls: list[int] (ARRAY<INT>)
-- columns: n: str (VARCHAR)
```

## A NULL argument of a call typed by its argument's type

```sql
SELECT list_slice(n, 1, 2) AS s, array_slice(note, 1, 2) AS t, repeat(note, 2) AS r, repeat(name, 2) AS m FROM t
-- columns: s: list[int] | None (ARRAY<INT>)
-- columns: t: str | None (TEXT)
-- columns: r: str | None (VARCHAR)
-- columns: m: str (VARCHAR)
```

## Maps

```sql
SELECT map_keys(m) AS k, map_values(m) AS vs, element_at(m, 'k') AS ea FROM t
-- columns: k: list[str] (ARRAY<VARCHAR>)
-- columns: vs: list[int] (ARRAY<INT>)
-- columns: ea: list[int] (ARRAY<INT>)

-- A value may be missing.
SELECT m['k'] AS v, map_extract_value(m, 'k') AS mv FROM t
-- columns: v: int | None (INT)
-- columns: mv: int | None (INT)
```

## Aggregates

```sql
-- NULL over no rows.
SELECT arg_max(name, made) AS latest, any_value(name) AS av, list(name) AS names, max(x, 3) AS top FROM t
-- columns: latest: str | None (VARCHAR)
-- columns: av: str | None (VARCHAR)
-- columns: names: list[str] | None (ARRAY<VARCHAR>)
-- columns: top: list[float] | None (ARRAY<DOUBLE>)

-- A group has a row.
SELECT arg_max(name, made) AS latest, first(name) AS f, array_agg(name) AS names, max(x, 3) AS top FROM t GROUP BY made
-- columns: latest: str (VARCHAR)
-- columns: f: str (VARCHAR)
-- columns: names: list[str] (ARRAY<VARCHAR>)
-- columns: top: list[float] (ARRAY<DOUBLE>)

-- A group can hold only NULLs, in the value or in the order.
SELECT arg_max(note, made) AS n, arg_max(name, seen) AS s, list(note) AS notes FROM t GROUP BY made
-- columns: n: str | None (VARCHAR)
-- columns: s: str | None (VARCHAR)
-- columns: notes: list[str] (ARRAY<VARCHAR>)
```

## Struct fields

```sql
SELECT st.a AS a, t.st.a AS ta, st.b.c AS c, st['a'] AS sa, struct_extract(st, 'a') AS e, struct_keys(st) AS ks FROM t
-- columns: a: int | None (INT)
-- columns: ta: int | None (INT)
-- columns: c: str | None (VARCHAR)
-- columns: sa: int | None (INT)
-- columns: e: int | None (INT)
-- columns: ks: list[str] (ARRAY<VARCHAR>)

-- Field names match in any case.
SELECT st.A AS a, st['A'] AS sa FROM t
-- columns: a: int | None (INT)
-- columns: sa: int | None (INT)

-- A relation named like the struct column without a column of that name.
SELECT st.a AS a FROM t AS st
-- columns: a: int | None (INT)
```

## A relation's column wins over a struct field

```sql
SELECT st.a AS a FROM t, (SELECT CAST(1 AS INTEGER) AS a) AS st
-- columns: a: int (INT)
```

## Struct and row literals

```sql
SELECT {'x': 1, 'y': 'a'} AS s, struct_pack(x := 1) AS p, row(1, 'a') AS r, (1, 'a') AS tu, struct_extract(row(1, 'a'), 1) AS f
-- columns: s: dict[str, int | str] (STRUCT(x INT, y TEXT))
-- columns: p: dict[str, int] (STRUCT(x INT))
-- columns: r: tuple[int, str] (ROW(INT, TEXT))
-- columns: tu: tuple[int, str] (ROW(INT, TEXT))
-- columns: f: int | None (INT)
```

## Session functions

```sql
SELECT current_user AS u, session_user AS su, current_catalog AS c, current_role AS r, user AS us, current_user() AS cu
-- columns: u: str (VARCHAR)
-- columns: su: str (VARCHAR)
-- columns: c: str (VARCHAR)
-- columns: r: str (VARCHAR)
-- columns: us: str (VARCHAR)
-- columns: cu: str (VARCHAR)

SELECT today() AS d, uuid() AS id, version() AS ver, current_database() AS db, current_schema() AS sc
-- columns: d: datetime.date (DATE)
-- columns: id: uuid.UUID (UUID)
-- columns: ver: str (VARCHAR)
-- columns: db: str (VARCHAR)
-- columns: sc: str (VARCHAR)
```

## A column named like a session macro wins

```sql
SELECT user, current_user FROM u
-- columns: user: int (INT)
-- columns: current_user: int (INT)
```

## An alias named like a session macro wins

```sql
SELECT 1 AS "user", user, current_user AS cu, (SELECT user) AS s FROM t
-- columns: user: int (INT)
-- columns: user: None (None)
-- columns: cu: str (VARCHAR)
-- columns: s: str (VARCHAR)
```

## A NULL argument that does not give NULL proves nothing

```sql
SELECT n FROM t WHERE list_intersect(l, n) IS NOT NULL
-- columns: n: list[int] | None (ARRAY<INT>)

SELECT note FROM t WHERE element_at(m, note) IS NOT NULL
-- columns: note: str | None (VARCHAR)

SELECT n FROM t WHERE list_reverse(n) IS NOT NULL
-- columns: n: list[int] (ARRAY<INT>)
```

## HAVING proves a value in a group, not in each row

```sql
SELECT last(note) AS l, arg_max_null(note, made) AS a, max(note) AS m FROM t GROUP BY made HAVING max(note) IS NOT NULL
-- columns: l: str | None (VARCHAR)
-- columns: a: str | None (VARCHAR)
-- columns: m: str (VARCHAR)

SELECT last(note) AS l FROM t WHERE note IS NOT NULL GROUP BY made HAVING count(*) > 1
-- columns: l: str (VARCHAR)
```

## Lists of fixed-size arrays

```sql
SELECT flatten(pairs) AS f, list_append(pairs, [1, 2]) AS a, list_concat([l], pairs) AS c FROM w
-- columns: f: list[int] (ARRAY<INT>)
-- columns: a: list[tuple[int, ...]] (ARRAY<ARRAY<INT>[2]>)
-- columns: c: list[tuple[int, ...]] (ARRAY<ARRAY<INT>[2]>)

-- Arrays of another element type have no type sqlty can name.
SELECT list_concat(pairs, [CAST([1.5, 2] AS DOUBLE[2])]) AS m FROM w
-- columns: m: None (None)
```

## A slice with a NULL bound is NULL

```sql
SELECT l[NULL:2] AS a, l[1:NULL] AS b, l[:2] AS c FROM t
-- columns: a: list[int] | None (ARRAY<INT>)
-- columns: b: list[int] | None (ARRAY<INT>)
-- columns: c: list[int] (ARRAY<INT>)
```

## Rows of structs and empty rows

```sql
SELECT row(st, 1) AS r, row() AS e FROM t
-- columns: r: tuple[dict[str, int | dict[str, str]], int] (ROW(STRUCT(a INT, b STRUCT(c VARCHAR)), INT))
-- columns: e: None (ROW())
```

## Results DuckDB computes at run time stay unknown

```sql
SELECT list_aggregate(l, 'sum') AS a, current_setting('threads') AS s FROM t
-- columns: a: None (None)
-- columns: s: None (None)
```

## Names, positions and subscripts of nested values

```sql
-- A field name DuckDB quotes, and one with a quote in it.
SELECT {'a b': 1, 'c': 'x'} AS s, {'a b': 1, 'c': 'x'}['a b'] AS ab, {'a"b, c': 1, 'd': 'x'}.d AS d
-- columns: s: dict[str, int | str] (STRUCT("a b" INT, c TEXT))
-- columns: ab: int | None (INT)
-- columns: d: str | None (TEXT)

-- A field by position, a map value by name, a character of a string.
SELECT struct_extract_at(st, 1) AS a, m.k AS k, name[1] AS c FROM t
-- columns: a: int | None (INT)
-- columns: k: int | None (INT)
-- columns: c: str | None (VARCHAR)

-- `struct_pack` names a field after its column.
SELECT struct_pack(name, t.x) AS s FROM t
-- columns: s: dict[str, str | float] (STRUCT(name VARCHAR, x DOUBLE))

-- A NULL list adds nothing to the type.
SELECT list_concat(l, NULL) AS c FROM t
-- columns: c: list[int] (ARRAY<INT>)
```

## What sqlty cannot read stays unknown

```sql
SELECT list_append(l, getvariable('v')) AS a, map_keys(getvariable('m')) AS k, st[name] AS s, struct_pack(1) AS p, {'v': getvariable('v')} AS d FROM t
-- columns: a: None (None)
-- columns: k: None (None)
-- columns: s: None (None)
-- columns: p: None (None)
-- columns: d: None (None)

-- `st` may have a column `a`.
SELECT st.a AS a FROM read_csv('f.csv') AS st, t
-- columns: a: None (None)

SELECT name.a AS a FROM t
-- columns: a: None (None)
```

## Rules

```sql
SELECT list_concat(l, n) AS c, list_value(1, 2) AS v, list_append(l, 1) AS a, list_prepend(1, l) AS p, list_intersect(l, n) AS i FROM t
-- rules: c: duckdb.list.concat / duckdb.list.concat
-- rules: v: duckdb.list.value / duckdb.list.value
-- rules: a: duckdb.list.append / duckdb.list.append
-- rules: p: duckdb.list.prepend / duckdb.list.prepend
-- rules: i: duckdb.list.intersect / duckdb.list.intersect

SELECT list_slice(l, 1, 2) AS s, array_slice(name, 1, 2) AS n, list_element(l, 1) AS e FROM t
-- rules: s: duckdb.list.slice / duckdb.list.slice
-- rules: n: duckdb.list.slice-string / duckdb.list.slice-string
-- rules: e: duckdb.nested.subscript / duckdb.nested.subscript

SELECT map_keys(m) AS k, map_values(m) AS v, element_at(m, 'k') AS ea, row(1, 2) AS r, struct_pack(x := 1) AS p FROM t
-- rules: k: duckdb.nested.map-keys / duckdb.nested.map-keys
-- rules: v: duckdb.nested.map-values / duckdb.nested.map-values
-- rules: ea: duckdb.nested.map-extract / duckdb.nested.map-extract
-- rules: r: duckdb.nested.row / duckdb.nested.row
-- rules: p: duckdb.nested.struct-pack / duckdb.nested.struct-pack

SELECT max(x) AS m, arg_max(name, made) AS a, arg_max_null(name, made) AS an, mode(name) AS o FROM t
-- rules: m: duckdb.aggregate.extreme / duckdb.aggregate.extreme
-- rules: a: duckdb.aggregate.arg-extreme / duckdb.aggregate.arg-extreme
-- rules: an: duckdb.aggregate.arg-extreme-null / duckdb.aggregate.arg-extreme-null
-- rules: o: duckdb.aggregate.mode / duckdb.aggregate.mode
```
