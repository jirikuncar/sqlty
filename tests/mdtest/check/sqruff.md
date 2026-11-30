# sqruff

```toml
[tool.sqlty.rules]
sqruff = "warn"
stale-rewrite = "ignore"
```

## Escapes - the underline is on the source

```python
# error[49:50]: [sqruff] "AL05: Alias 'U' is never used in SELECT statement."
q = "--sql\nSELECT 'a\\b' AS s, name FROM users u"
```

## Findings sqlty leaves alone

A finding on a placeholder is dropped, layout is left to sqlty format, and a
suppression sits on the line the query starts.

```python
# error:
a = "--sql\nSELECT a FROM t JOIN u ON t.id = u.id WHERE x = %(x)s AND y = %s"
# error:
b = """--sql
select a,b from t where x=1"""
# error:
c = "--sql\nSELECT name FROM users GROUP BY 1 ORDER BY name"  # sqlty: ignore[sqruff]
```

## Off by default

```toml
[tool.sqlty.rules]
sqruff = "ignore"
```

```python
# error:
q = "--sql\nSELECT name FROM users GROUP BY 1 ORDER BY name"
```
