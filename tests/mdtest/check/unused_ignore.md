# Unused ignore

`unused-ignore` warns by default about a comment that suppresses nothing.

## On by default

```python
# error: [unused-ignore] "'# sqlty: ignore' suppresses no diagnostic"
x = 1  # sqlty: ignore
# error: [unused-ignore] "'# sqlty: ignore[select-star]' suppresses no diagnostic"
y = 2  # sqlty: ignore[select-star]
```

## Turned off

```toml
[tool.sqlty.rules]
unused-ignore = "ignore"
```

```python
x = 1  # sqlty: ignore
# error:
```

## At error severity

```toml
[tool.sqlty.rules]
unused-ignore = "error"
```

A listed rule that suppresses nothing is reported.

```python
from sqlty import SQL

# error: [unused-ignore] "'# sqlty: ignore[select-star]' suppresses no diagnostic"
q = SQL[tuple[int]]("--sql\nSELECT id::INTEGER FROM users")  # sqlty: ignore[select-star]
```

A comment that suppresses a diagnostic is not reported.

```python
from sqlty import SQL

# error:
q = SQL[tuple[int]]("--sql\nSELECT * FROM users")  # sqlty: ignore[select-star-no-schema]
```

Each listed rule is checked separately.

```python
from sqlty import SQL

# error: [unused-ignore] "'# sqlty: ignore[select-star]' suppresses no diagnostic"
q = SQL[tuple[int]]("--sql\nSELECT * FROM users")  # sqlty: ignore[select-star, select-star-no-schema]
```
