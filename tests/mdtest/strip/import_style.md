# Strip with Configurable Import Style

`strip` unwraps only the wrapper written in the configured import style. The three spellings,
and the import line they need, are covered by the round trips in [round_trip.md](round_trip.md).

## Non-managed SQL[T] with alias is not stripped

```toml
[tool.sqlty]
import-style = "from sqlty import SQL as Q"
```

```python
q = Q[int]("SELECT 1")
# stripped: q = Q[int]("SELECT 1")
```

## A wrapper in another style is not stripped

```toml
[tool.sqlty]
import-style = "from sqlty import SQL as Q"
```

```python
import sqlty
q = sqlty.SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
# stripped: import sqlty
# stripped: q = sqlty.SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
```
