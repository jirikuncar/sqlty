# Magic Codec

The magic codec decodes a `--sql` string literal into an `SQL[tuple[...]]` call, and leaves every other literal alone.

## Simple integer query

```python
q = "--sql\nSELECT 1::INTEGER"
# decoded: q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
```

## The `-- sql` marker

```python
q = "-- sql\nSELECT 1::INTEGER"
# decoded: q = SQL[tuple[int]]("-- sql\nSELECT 1::INTEGER")
```

## Triple-quoted strings keep their quotes

```python
a = """--sql
SELECT 1::INTEGER
"""
b = '''--sql
SELECT id::INTEGER, name::TEXT
'''
# decoded: a = SQL[tuple[int]]("""--sql
# decoded: SELECT 1::INTEGER
# decoded: """)
# decoded: b = SQL[tuple[int, str]]('''--sql
# decoded: SELECT id::INTEGER, name::TEXT
# decoded: ''')
```

## Whitespace before the marker

```python
q = """  --sql
SELECT 1::INTEGER
  """
# decoded: q = SQL[tuple[int]]("""  --sql
# decoded: SELECT 1::INTEGER
# decoded:   """)
```

## Strings that are left alone

A string without the marker, plain text, invalid SQL, and DML without `RETURNING` are unchanged.

```python
q = "SELECT 1"
# decoded: q = "SELECT 1"
```

```python
q = "just a normal string"
# decoded: q = "just a normal string"
```

```python
q = "--sql\nNOT VALID SQL"
# decoded: q = "--sql\nNOT VALID SQL"
```

```python
q = "--sql\nUPDATE users SET name = 'x'"
# decoded: q = "--sql\nUPDATE users SET name = 'x'"
```

## The example from the GitHub issue

A bytes literal is not decoded, with or without a cast, and in a whole file.

```python
b'q = """--sql\nSELECT 1::INTEGER\n"""'
# decoded: b'q = """--sql\nSELECT 1::INTEGER\n"""'
```

```python
b'q = """--sql\nSELECT 1\n"""'
# decoded: b'q = """--sql\nSELECT 1\n"""'
```

```python
b'from sqlty import magic\n\nq = """--sql\nSELECT 1::INTEGER\n"""\n'
# decoded: b'from sqlty import magic\n\nq = """--sql\nSELECT 1::INTEGER\n"""\n'
```
