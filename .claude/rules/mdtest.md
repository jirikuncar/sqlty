---
paths:
  - "tests/mdtest/**"
  - "tests/_mdtest/**"
  - "rust/mdtest/**"
  - "docs/**/*.md"
  - "python/README.md"
---

# Markdown tests (mdtest)

Every new feature, bug fix, or behavior change **must** have an mdtest. The
format follows [ty's mdtest](https://github.com/astral-sh/ruff/blob/main/crates/ty_test/README.md);
the plugin is `tests/_mdtest/`, and `mdtest_paths` in `pyproject.toml` lists
the collected files: `tests/mdtest/` (specification), `docs/` and `python/README.md`
(user docs, also the Zensical site; `docs/reference/rules/` has one page per lint rule, also
printed by `sqlty rule NAME`). Every test runs through `sqlty.core`.

## Where to add tests

User-visible behavior belongs in `docs/guide/` too; edge cases only in
`tests/mdtest/`. A new lint rule is its page `docs/reference/rules/<name>.md`, with the front matter
(`order`, `group`, `severity`, `fixable`, `summary`, `origin`) that is the only place its metadata
is written, and its check code. The `sqlty-rules` crate generates `Rule` and the Python `RULES`
from the pages, and `build.rs` fails on a page that breaks the format; `make generate-docs` adds
its row to the table of `docs/reference/rules.md`.

| Feature area | Directory | Example file |
|-------------|-----------|-------------|
| Type inference | `tests/mdtest/type_inference/` | `basic_types.md` |
| SQL dialects | `tests/mdtest/postgres/`, `mysql/`, `sqlite/`, `duckdb/` | `select.md` |
| Query shapes across dialects | `tests/mdtest/corpus/` | `outer_joins.md` |
| Nullability | `tests/mdtest/nullability/` | `inference.md` |
| Rewriting | `tests/mdtest/rewrite/` | `basic_rewrite.md` |
| Stripping | `tests/mdtest/strip/` | `basic_strip.md` |
| Formatting | `tests/mdtest/format/` | `format.md` |
| Lint rules | `tests/mdtest/check/` | `type_annotation.md` |
| Row types read from source | `tests/mdtest/types/` | `row_types.md` |
| Magic codec | `tests/mdtest/codec/` | `basic_codec.md` |
| `.sql` query files | `tests/mdtest/queries/` | `named_queries.md` |
| Completion | `tests/mdtest/completion/` | `completion.md` |
| Hover | `tests/mdtest/hover/` | `hover.md` |
| Go to definition | `tests/mdtest/definition/` | `definition.md` |
| Signature help | `tests/mdtest/signature/` | `signature.md` |
| Highlighting | `tests/mdtest/highlighting/` | `highlighting.md` |

## Structure

- A heading with assertions is a test, named by its headings joined with
  ` - ` (the H1 title excluded).
- Setup is inherited by nested headings, code is not: an unlabelled `toml`
  block is `[tool.sqlty]` config (unknown keys and rules are errors); a
  `` `schema.sql`: `` label before a block makes it a file, and `schema` names it unless
  set (`schema = []` for none); a labelled `.py`
  file is a helper module (`pkg/db.py` is `pkg.db`) for `# error:` checks, and with
  `# error:` assertions of its own is also checked as that module.
- Each block with assertions is checked on its own, together with the
  assertion-free python blocks right before it (literate setup); later
  blocks are not part of it. Prose may sit between blocks.
- A `sql` block holds one query per run of assertions: the next query starts
  on the first code line, `-- error:` or repeated assertion kind after a
  `-- inferred:`, `-- columns:` and the like. Write variants of one behavior as queries of one block.
- Other languages (`bash`, `text`, ...) and blocks tagged ```` ```python ignore ````
  are prose.
- Directives: `<!-- mdtest:skip reason -->`, `<!-- mdtest:xfail reason -->`.
- Python sections run at every `python-version` from 3.12 to 3.15. One whose result
  depends on the version sets `python-version` (or `requires-python`), runs at that
  version alone, and names its row of the `r[hosts.python.versions]` table.
- An `` `against.sql`: `` file makes `# error:` assert what `sqlty breaking`
  reports (`core.breaking_source()`): the diagnostics that are new when the code
  is checked against that schema instead of its own.
  In a ```` ```sql migration ```` block, `-- error:` asserts what the migration
  rules report for the block's statements that `against.sql` does not have
  (`_core.check_migrations()`).
- In a ```` ```sql schema ```` block, `-- error:` asserts what `sqlty check` reports on
  the block as the schema itself (`migrations::check_schema`), such as `tenant-policy`.

````markdown
## Schema-based TypedDict mismatch

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: str

# error: [column-count-mismatch] "User has 1 fields but query returns 2 columns"
q = SQL[User]("--sql\nSELECT id, name FROM users")
```
````

## Assertions

| Assertion | Where | Compared with |
|-----------|-------|---------------|
| `-- inferred:` | in the `sql` block | `analyzer::infer_type` |
| `-- expanded:` | in the `sql` block | `analyzer::expand_star` |
| `-- columns:` | in the `sql` block | `analyzer::analyze_select`: `name: type (SQL_TYPE)` per line |
| `-- json:` | in the `sql` block | `analyzer::analyze_select`: `name: shape` per JSON column of known shape |
| `-- rules:` | in the `sql` block | `analyzer::explain_select`: `name: type-rule-id / nullability-rule-id` per column, `-` for none |
| `-- params:` | in the `sql` block | `analyzer::analyze_params`: `number-or-name: type (SQL_TYPE)` per parameter, then ` NULL` or ` NOT NULL` when known |
| `# rewritten:` | `python`, whole code | `sqlty rewrite` without imports |
| `# rewritten-file:` | `python`, whole code | `sqlty rewrite` |
| `# stripped:` | `python`, whole code | `sqlty strip` |
| `# fixed:` | `python`, whole code | `sqlty check --fix` |
| `# decoded:` | `python`, whole code | magic codec `decode()` without imports or the `# coding:` line |
| `# completions:` | `python`, at its `<CURSOR>` | `locate::complete`: `label kind detail` per item, the first ten then `...`; `None` for none |
| `# hover:` | `python`, at its `<CURSOR>` | `locate::hover`: the Markdown contents; `None` for none |
| `# definition:` | `python`, at its `<CURSOR>` | `locate::definition`: `file:line text` in the schema, `query text` in the query; `None` for none |
| `# signature:` | `python`, at its `<CURSOR>` | `locate::signature_help`: an overload per line, the active one after `> ` with its parameter in `**`; `None` for none |
| `# highlighted:` | `python`, whole code | `Queries::highlights`: `kind text` per colored token, a line each; `None` for none |
| `# rows:` | `python`, whole code | `extract_type_definitions`: each row type as `name kind` plus `as`, `params=`, `closed`, `extra_items=`, `owner=`, `bases=`, `allows_extra` where they apply, an `error:` line per inheritance error, then a line per field: `name?:` when not required, `annotation -> type` (`?` unknown), then `lax`, `opaque`, `columns=`, `coerced=`; `None` for none |
| `# drivers:` | `python`, whole code | `module::facts`: `line entry-id` per recognised driver call; `None` for none |
| `# error: [rule] "message"` | end of its line, or on the line above | `sqlty check`; `sqlty breaking` with an `against.sql` |

- Consecutive comments of one kind form a multi-line value.
- `# error:` takes a rule, a message substring, or both. A test with any
  `# error:` fails on every diagnostic it doesn't assert; a bare `# error:`
  asserts there are none.
- `# error[9:19]:` also asserts the columns the diagnostic underlines (`start`
  and `end`): 1-based characters, the end one past the last. A column on another
  line than the diagnostic's is written `+1.5`. `make update-mdtest` drops ranges.

Each crate runs the assertions it implements, from `rust/mdtest/`: sqlty-sql the
SQL ones and `# error:`, sqlty-format `# formatted:` and the `sqruff` rule's diagnostics,
sqlty-python the rest, `# error:` too, and the SQL ones of `driver` sections. pytest
runs `# decoded:`, which needs the Python codec.

## Workflow

1. Write the code with empty assertions (`# rewritten:`, `# error:`).
2. `make update-mdtest` fills them in; errors are written above their lines.
3. Review the diff, then commit.

`MDTEST_FILTER=check/user_types cargo test -p sqlty-python --test mdtest` (in `rust/`)
reruns one file; `MDTEST_UPDATE=1` writes the actual values.
