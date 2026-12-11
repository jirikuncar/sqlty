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
    st STRUCT(a INT, b VARCHAR) NOT NULL, m MAP(VARCHAR, INT) NOT NULL
);
```

## Lists

<!-- mdtest:xfail planned: r[sql.types.duckdb-generic-functions] -->

```sql
-- The argument's type: reordered, sliced or filtered lists.
SELECT list_reverse(l) AS r, array_reverse(v) AS ar, list_sort(v) AS s, list_distinct(l) AS d, list_slice(l, 1, 2) AS sl FROM t
-- columns: r: list[int] (ARRAY<INT>)
-- columns: ar: list[str] (ARRAY<VARCHAR>)
-- columns: s: list[str] (ARRAY<VARCHAR>)
-- columns: d: list[int] (ARRAY<INT>)
-- columns: sl: list[int] (ARRAY<INT>)

-- A NULL list gives NULL.
SELECT list_reverse(n) AS r FROM t
-- columns: r: list[int] | None (ARRAY<INT>)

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

-- An element may be missing.
SELECT list_element(l, 1) AS e, list_position(l, 1) AS p FROM t
-- columns: e: int | None (INT)
-- columns: p: int | None (INT)

-- A list of the arguments, and a flattened list.
SELECT list_value(1, 2) AS lv, flatten([l]) AS f FROM t
-- columns: lv: list[int] (ARRAY<INT>)
-- columns: f: list[int] (ARRAY<INT>)
```

## Maps

<!-- mdtest:xfail planned: r[sql.types.duckdb-generic-functions] -->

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

## Struct fields

<!-- mdtest:xfail planned: r[sql.types.duckdb-generic-functions] -->

```sql
SELECT st.a AS a, st['b'] AS b, struct_extract(st, 'a') AS e, struct_keys(st) AS ks FROM t
-- columns: a: int | None (INT)
-- columns: b: str | None (VARCHAR)
-- columns: e: int | None (INT)
-- columns: ks: list[str] (ARRAY<VARCHAR>)
```

## A relation named like the struct column wins

```sql
SELECT st.a AS a FROM t, (SELECT CAST(1 AS INTEGER) AS a) AS st
-- columns: a: int (INT)
```

## Struct and row literals

<!-- mdtest:xfail planned: r[sql.types.duckdb-structs] -->

```sql
SELECT {'x': 1, 'y': 'a'} AS s, struct_pack(x := 1) AS p, row(1, 'a') AS r
-- columns: s: dict[str, int | str] (STRUCT(x INT, y TEXT))
-- columns: p: dict[str, int] (STRUCT(x INT))
-- columns: r: tuple[int, str] (ROW(INT, TEXT))
```

## Session functions

<!-- mdtest:xfail planned: r[sql.types.duckdb-session] -->

```sql
SELECT current_user AS u, session_user AS su, current_catalog AS c, current_role AS r, user AS us, current_user() AS cu
-- columns: u: str (TEXT)
-- columns: su: str (TEXT)
-- columns: c: str (TEXT)
-- columns: r: str (TEXT)
-- columns: us: str (TEXT)
-- columns: cu: str (TEXT)

SELECT today() AS d, uuid() AS id, version() AS ver, current_database() AS db, current_schema() AS sc
-- columns: d: datetime.date (DATE)
-- columns: id: uuid.UUID (UUID)
-- columns: ver: str (TEXT)
-- columns: db: str (TEXT)
-- columns: sc: str (TEXT)
```

## Results DuckDB computes at run time stay unknown

```sql
SELECT list_aggregate(l, 'sum') AS a, current_setting('threads') AS s, greatest(1, 2.5) AS g FROM t
-- columns: a: None (None)
-- columns: s: None (None)
-- columns: g: None (None)
```
