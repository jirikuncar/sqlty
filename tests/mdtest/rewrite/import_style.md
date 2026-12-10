# Configurable Import Style

The `import-style` config controls the import line and wrapper prefix.

## Module alias with datetime type

```toml
[tool.sqlty]
import-style = "import sqlty as y"
```

```python
q = "--sql\nSELECT created_at::TIMESTAMP FROM events"
# rewritten: q = y.SQL[tuple[datetime.datetime]]("--sql\nSELECT created_at::TIMESTAMP FROM events")
# rewritten-file: import datetime
# rewritten-file: import sqlty as y
# rewritten-file: q = y.SQL[tuple[datetime.datetime]]("--sql\nSELECT created_at::TIMESTAMP FROM events")
```

## Idempotent rewrite with alias

Already-wrapped source using the configured alias is unchanged:

```toml
[tool.sqlty]
import-style = "from sqlty import SQL as Q"
```

```python
q = Q[tuple[int]]("--sql\nSELECT 1::INTEGER")
# rewritten: q = Q[tuple[int]]("--sql\nSELECT 1::INTEGER")
```
