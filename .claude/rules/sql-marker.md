---
paths:
  - "tests/**"
  - "src/sqlty/**"
  - "rust/crates/*/tests/**"
  - "rust/crates/*/src/**"
  - "rust/fuzz/**"
  - "editors/vscode/fixture/**"
  - "docs/assets/playground/**"
  - "npm/wasm/example/**"
  - "docs/**/*.md"
  - "README.md"
  - "python/README.md"
  - "examples/**"
  - "skills/**"
---

# The `--sql\n` marker

- Write `--sql\n`, never `--sql ` with a space: a space makes the whole line a SQL comment,
  so the query is empty and is not wrapped.
- In a triple-quoted string, end the marker line with a real newline.
- `-- sql\n` is an alternative marker that MySQL also reads as a comment.

```python
q = "--sql\nSELECT id::INTEGER FROM users"
q = """--sql
SELECT id::INTEGER, name::TEXT FROM users"""
```

- `rewrite` and `strip` edit only the `SQL[T]()` wrapper, so `strip(rewrite(x)) == x`,
  except for an import line `strip` removes (`from sqlty import SQL`, `UNTYPED`,
  `NoParams`, or the configured `import-style` line).
- `check --fix` edits content: its `inline-sql-comment`, `select-star` and
  `mysql-sql-marker` fixes.
