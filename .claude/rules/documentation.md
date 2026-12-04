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

Docstrings belong to the public API only (`sqlty`, `sqlty.core`, `sqlty.drivers.*`,
`sqlty.magic`, `sqlty.lexer`); private `_*` modules have none (`scripts/check_comments.py`).
Write docstrings that say **what problem** the function solves and how to use it.
Include examples that an AI agent or a developer new to the codebase can copy-paste.
Use the `Example:` doctest convention:

```python
def analyze_select(sql: str, *, dialect: str = "postgres") -> list[ColumnInfo] | None:
    """Result columns of a query, or ``None`` when it returns no rows or doesn't parse.

    Example:
        >>> analyze_select("SELECT id::INTEGER FROM users")
        [ColumnInfo(name='id', python_type='int', sql_type='INT')]
    """
```

## CLI `--help` text

CLI help text should be concise but complete enough for an AI agent to use the
tool without reading source code. Include the most common usage pattern first:

```text
sqlty rewrite .          # "--sql\n..." → SQL[T]("--sql\n...")
sqlty check .            # lint for type mismatches
sqlty strip .            # SQL[T]("--sql\n...") → "--sql\n..."
```

## README and docs

- `tests/test_core_invariants.py` checks idempotency and round trips over every
  mdtest code block: new mdtests extend it automatically.
- `docs/reference/configuration.md`, `cli.md` and `rules.md` hold tables between
  `<!-- generated:NAME -->` markers, rendered by `scripts/generate_docs.py` from `KEY_DOCS` in
  the script itself, the clap commands of `sqlty-cli` and the rule pages. Edit those, then run
  `make generate-docs`; `test_generated_reference_is_current` fails on drift.
- `tests/test_docs.py` checks that every rule has a page in `docs/reference/rules/`, that
  relative links resolve, that `examples/` need no rewrite, and runs the
  `>>>` examples in `docs/reference/python-api.md`.
- The comparison pages, `docs/vs-*.md` and their hub `docs/alternatives.md`, state facts
  about other tools as of the release in their `verified` front matter; each release re-verifies them ([release](../skills/release/SKILL.md)).
- Focus on **motivated examples** — show the problem first, then the solution.
- Always show complete working code, not snippets.
