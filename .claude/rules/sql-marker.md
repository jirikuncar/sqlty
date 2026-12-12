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

# The `--sql\n` convention

**Always use `--sql\n` (newline escape) after the `--sql` prefix, not a space.**

`--sql SELECT ...` with a space is a SQL comment — the parser sees an
empty query and the string is **not** wrapped. The newline makes the
parser treat `--sql` as a comment line and the query starts on the next line.

```python
# Correct — parser sees --sql as comment, SELECT as the query
q = "--sql\nSELECT id::INTEGER FROM users"

# Wrong — entire line is a SQL comment, parser sees empty query
q = "--sql SELECT id::INTEGER FROM users"
```

`rewrite`/`strip` never modify string content, only the `SQL[T]()` wrapper,
so `strip(rewrite(x)) == x` for files without wrappers or a hand-written
import line that `strip` removes (`from sqlty import SQL`, `from SQLTy import
UNTYPED`, `from SQLTy import NoParams`, or the configured `import-style` line). `check --fix` is the exception: its
`inline-sql-comment`, `select-star` and `mysql-sql-marker` fixes edit content.
`-- sql\n` is an alternative marker that MySQL also reads as a comment.
For triple-quoted multiline strings, use a real newline:

```python
q = """--sql
SELECT id::INTEGER, name::TEXT FROM users"""
```
