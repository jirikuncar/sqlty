# Basic Rewrite

A `--sql` string with typed columns is wrapped as `SQL[tuple[...]]` and gets its import; every other string is left alone.

## Multiple columns

```python
q = "--sql\nSELECT id::INTEGER, name::TEXT FROM users"
# rewritten: q = SQL[tuple[int, str]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# rewritten-file: from sqlty import SQL
# rewritten-file: q = SQL[tuple[int, str]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

## String without --sql prefix is not rewritten

```python
q = "SELECT 1::INTEGER"
# rewritten: q = "SELECT 1::INTEGER"
```

## Marked string joined with `+` is not rewritten

The query is the whole concatenation, so wrapping its first literal would be wrong.

```python
q = "--sql\nSELECT id::INTEGER FROM users" + " WHERE id = 1"
r = "SELECT id::INTEGER FROM users WHERE " + "--sql\nid = 1"
# rewritten: q = "--sql\nSELECT id::INTEGER FROM users" + " WHERE id = 1"
# rewritten: r = "SELECT id::INTEGER FROM users WHERE " + "--sql\nid = 1"
```

```python
# error:
q = "--sql\nSELECT id FROM users WHERE " + where
```
