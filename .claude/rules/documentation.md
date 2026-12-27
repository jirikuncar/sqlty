---
paths:
  - "docs/**"
  - "README.md"
  - "python/README.md"
  - "src/sqlty/**/*.py"
  - "rust/crates/sqlty-cli/src/**"
  - "scripts/generate_docs.py"
---

# Documentation

## Docstrings

- Only the public API has docstrings (`sqlty`, `sqlty.core`, `sqlty.drivers.*`,
  `sqlty.magic`, `sqlty.lexer`); private `_*` modules have none.
- Say what problem the function solves and how to use it, with an `Example:` doctest:

```python
def analyze_select(sql: str, *, dialect: str = "postgres") -> list[ColumnInfo] | None:
    """Result columns of a query, or ``None`` when it returns no rows or doesn't parse.

    Example:
        >>> analyze_select("SELECT id::INTEGER FROM users")
        [ColumnInfo(name='id', python_type='int', sql_type='INT')]
    """
```

## CLI `--help`

- Complete enough to use the tool without reading source; the most common usage first:

```text
sqlty rewrite .          # "--sql\n..." → SQL[T]("--sql\n...")
sqlty check .            # lint for type mismatches
sqlty strip .            # SQL[T]("--sql\n...") → "--sql\n..."
```

## Pages

- Show the problem first, then the solution, as complete working code.
- `docs/reference/configuration.md`, `cli.md` and `rules.md` hold tables between
  `<!-- generated:NAME -->` markers, and rule pages the patterns they match. Edit their
  sources (`KEY_DOCS` in `scripts/generate_docs.py`, the clap commands of `sqlty-cli`, the
  rule pages, `sqlty-sql/patterns/*.toml`), then run
  `make generate-docs` (`test_generated_reference_is_current`).
- `tests/test_docs.py` checks rule pages, relative links, `examples/` and the `>>>` examples
  of `docs/reference/python-api.md`.
- The `docs/vs-*.md` pages and `docs/alternatives.md` state facts as of their `verified`
  front matter; [release](../skills/release/SKILL.md) re-verifies them.
