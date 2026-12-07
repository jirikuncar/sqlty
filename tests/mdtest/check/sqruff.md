# sqruff

```toml
[tool.sqlty.rules]
sqruff = "warn"
stale-rewrite = "ignore"
```

## Findings on the source

A finding on a placeholder is dropped, layout is left to sqlty format, and a
suppression sits on the line the query starts.

```python
# error[49:50]: [sqruff] "AL05: Alias 'U' is never used in SELECT statement. (postgres)"
q = "--sql\nSELECT 'a\\b' AS s, name FROM users u"

a = "--sql\nSELECT a FROM t JOIN u ON t.id = u.id WHERE x = %(x)s AND y = %s"
b = """--sql
select a,b from t where x=1"""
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

## The project's sqruff configuration

`.sqruff.ini` picks the rules, their options and rules outside the core set. The dialect
stays the project's and layout rules stay with `sqlty format`.

```toml
[tool.sqlty.rules]
sqruff = "warn"
stale-rewrite = "ignore"
```

`.sqruff.ini`:

```ini
[sqruff]
dialect = mysql
rules = core,ST02
exclude_rules = AL05,layout.spacing

[sqruff:rules:capitalisation.keywords]
capitalisation_policy = lower
```

```python
# error: [sqruff] "ST02: Unnecessary CASE statement. Use COALESCE function instead. (postgres, .sqruff.ini)"
a = "--sql\nselect case when x is null then y else x end as z from t"
# error: [sqruff] "CP01: Keywords must be lower case."
b = "--sql\nSELECT id from users"
c = "--sql\nselect a::int from t t1"
```
