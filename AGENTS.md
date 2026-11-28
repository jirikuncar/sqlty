# AGENTS.md — Development conventions for AI agents and contributors

Use `uv` for all Python commands. Setup, test and build commands and the
architecture live in [DEVELOPMENT.md](DEVELOPMENT.md).

- `SQL[T]` is a `str` subclass. It works anywhere a string works.
- Run `uv run prek run --all-files` before every commit and fix every error it
  reports; [DEVELOPMENT.md](DEVELOPMENT.md#hooks) lists the hooks.
- Never force-push, `--force-with-lease` included: resolve a rejected push without rewriting
  remote history.
- Every change gets an mdtest: see [Markdown tests](#markdown-tests-mdtest).
- Review rules for pull requests live in [REVIEW.md](REVIEW.md). Before handing a
  branch over, have a separate agent review it with the
  [`review` skill](.claude/skills/review/SKILL.md), given the branch name only.
  `.claude/skills/` is for contributors and not shipped, unlike `skills/`.
- [THREAT_MODEL.md](THREAT_MODEL.md) lists the trust boundaries a change must
  keep: no execution of analyzed code, generated code, files written.
- Plans live in `plans/`, named `YYYY-MM-DD-<slug>.md` after the day they were written.
  Delete a plan once it has shipped; move what is left to `plans/2026-02-13-future.md`
  or an issue.
- CI red for a reason the change did not cause is fixed in a separate pull request.
- This file and each `.claude/rules/` file stay under 200 lines, the
  [recommended size](https://code.claude.com/docs/en/memory#write-effective-instructions)
  (`test_agent_instructions_fit_the_recommended_size`). Move a topic that only some
  files need to a rule scoped to those `paths`.

## Topic rules

Claude Code loads these when it reads a matching file; other agents read the one that
fits before editing there.

| Rule | When |
|------|------|
| [inference-rules](.claude/rules/inference-rules.md) | Typing an operator, function or aggregate; the function catalog |
| [completion-budget](.claude/rules/completion-budget.md) | Completion, hover, catalog index, language server |
| [mdtest](.claude/rules/mdtest.md) | Writing or changing an mdtest |
| [documentation](.claude/rules/documentation.md) | Docstrings, `--help`, README, `docs/` |
| [type-checkers](.claude/rules/type-checkers.md) | mypy, ty and pyright on `src/sqlty` and examples |
| [agent-skills](.claude/rules/agent-skills.md) | The shipped `skills/` |

## AI disclosure

Follow the [AI-assisted contributions](CONTRIBUTING.md#ai-assisted-contributions)
policy: end every commit message with a `Co-Authored-By:` trailer naming the
agent, and say in the pull request description which agent was used and for what.

## Beyond the task

A fix or feature also leaves the code ready for the next change. Reread every function
you touched as a whole, not only the diff.

- **One level of abstraction per function.** A function either sequences named steps or
  does one step. Extract the step that sits at a lower level than its neighbours.
- **Names and homes.** A name says what the function does or returns, in the domain's
  words. It lives in the module that owns the concept. Rename or move it when the change
  makes either wrong.
- **A new `if` is a design question.** If the code was fine before the special case, the
  branch may stand for a missing variant, type, function or pass. Prefer that over a flag,
  a boolean parameter or a check of who the caller is. Fix the cause where it arises.
- **Small surfaces.** Public functions take at most five parameters; group the rest
  (as `Settings` does).
- **Bugs first.** A bug found on the way gets its own commit with a regression test,
  before the refactor or speedup that exposed it.

### Measure, do not assume

- A new field on a per-item struct (query, column, node, file), an allocation, clone,
  `format!`, regex compile or lock on a check path can dominate the profile. Measure CPU
  and peak RSS against the merge base (`make bench-ab`, `make bench-rust`): release build,
  same machine, identical output. Inside noise is neutral, not a win.
- Do nothing for input that cannot report: gate on a cheap check, compute lazily
  (`LazyCell`, `OnceLock`), parse on lookup.
- Do work once at the widest scope that stays correct: schema, then file, then query.
  Key caches by value, not address (addresses are reused). An index rebuilt on unrelated
  changes can lose to the scan it replaced: measure mixed inputs, not only the case you
  optimized.
- Memory scales linearly too: borrow (`&str`, `Cow`, `Arc`) instead of copying a schema
  or source per file. A cloned `Regex` starts with an empty cache; share it through `Arc`.
- Parallel work reports CPU next to wall time. Parsing workers use 32 MiB stacks; never
  hold a lock or sit in a `LazyLock` init while waiting on the pool; a forked child runs
  serially.

## Writing tests

Tests go through the public API of the package they test: a Rust crate's from its
`tests/` against its `pub` items, sqlty's from `sqlty`, `sqlty.core`, the CLI or
`sqlty._core` (sqlty-ext's API), never a private `sqlty._*` module. Keep a test in `src/`
only for what no public call can observe, such as an allocation or a catalog-entry count.
`scripts/internal-tests.txt` counts what does not yet, per package (`#[test]`s in `src/`,
private uses in pytest files);
`tests/test_public_api_tests.py` fails when one rises and asks to lower it when one falls.

Tests run in parallel and in random order. A test must not depend on another
having run, nor on the working directory or global state another changes.
A test that measures wall time is marked `timing`.

A test that needs a package sqlty does not depend on imports it at the top, and
the package goes in a dependency group (`[dependency-groups]` in `pyproject.toml`),
which `uv sync --all-groups` and CI install. Don't use `pytest.importorskip`: a
missing package would skip the test silently, and `No-exec harness intact` fails on
any new skip. Skip only on what CI does not provide everywhere: a server
(`SQLTY_PG_DSN`), a package installed for one job (`--with pymysql`) or with no
wheel for every Python (`duckdb`).

## Check budget

SQL and Python type inference have separate budgets. SQL inference must be faster than a
round trip to the database, or asking the database (as
[sqlx](https://github.com/launchbadge/sqlx) does at compile time) would be the better
checker. The round trip is PostgreSQL typing the same query (Parse and Describe)
over a Unix socket: about 100 µs on a machine whose `bench_project.py` calibration loop
takes 20 ms. Real setups are slower: 126 µs (socket) and 211 µs (TCP) on a loaded laptop
([Cybertec](https://www.cybertec-postgresql.com/en/?p=4197)), 230-400 µs within one
cloud zone ([Bailis](https://bailis.org/blog/communication-costs-in-real-world-networks/)).

Python inference (reading row types, wrappers, calls) must be no slower than
`ruff check` of the same files on one thread: it parses with ruff's parser and makes one
pass over the module, as a lint does.

| Inference | Measured as | Budget | Guarded by |
|-----------|-------------|--------|------------|
| SQL, per query | `analyze_query`: one parse typed for columns and parameters, as `check` does, schema loaded | 100 µs | `bench-ci` (fails) |
| Python, per file | `check_source` minus the SQL of its queries, schema loaded | `ruff check` per file | `bench-ci` `python_us_per_file` mean (fails) |

Cost grows at most linearly with input size: files, queries, tables, columns, statements,
nesting and line length. No `Vec::contains` dedupe, no clone of a table per statement,
no rescan of the source per query; use a `HashSet`, mutate in place, index once. Prove
it by doubling the input up to 32x and comparing the time.

## The `--sql\n` convention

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
import line that `strip` removes (`from sqlty import SQL`, `from sqlty import
UNTYPED`, `from sqlty import NoParams`, or the configured `import-style` line). `check --fix` is the exception: its
`inline-sql-comment`, `select-star` and `mysql-sql-marker` fixes edit content.
`-- sql\n` is an alternative marker that MySQL also reads as a comment.
For triple-quoted multiline strings, use a real newline:

```python
q = """--sql
SELECT id::INTEGER, name::TEXT FROM users"""
```

## Markdown tests (mdtest)

Every new feature, bug fix, or behavior change **must** have an mdtest. The
format follows [ty's mdtest](https://github.com/astral-sh/ruff/blob/main/crates/ty_test/README.md);
the plugin is `tests/_mdtest/`, and `mdtest_paths` in `pyproject.toml` lists
the collected files: `tests/mdtest/` (specification), `docs/` and `README.md`
(user docs, also the Zensical site; `docs/reference/rules/` has one page per lint rule, also
printed by `sqlty rule NAME`). Every test runs through `sqlty.core`.

Rest of the format: [`.claude/rules/mdtest.md`](.claude/rules/mdtest.md).

## No exec

`check` reads row types from source. It never executes, evaluates or imports what a
checked file names, so checking an untrusted pull request is safe. A harness keeps it so:

| Guard | Where | Catches |
|-------|-------|---------|
| Static scan | `tests/test_no_exec.py` | A call in `src/sqlty` to `exec`, `eval`, `compile`, `__import__`, `importlib.import_module`, `get_type_hints`, `types.new_class` and the like, outside `tests/no_exec_allowlist.txt` |
| Audit hook | `tests/_no_exec.py`, loaded for every test | At runtime, any `exec`/`eval` or import that sqlty code runs, charged to the innermost `src/sqlty` function |
| No I/O in the engine | `rust/crates/sqlty-sql/clippy.toml` (`sqlty-python` links it), run by `cargo clippy` | A file, process, network or standard stream call in `sqlty-sql` or `sqlty-python`; a test or `build.rs` that needs one says so with `#[expect(clippy::disallowed_methods, ...)]` |
| Integrity check | `scripts/check_no_exec_harness.py`, CI job `No-exec harness intact`, `make check-no-exec-harness` | Against the merge base: guard files edited or unloaded, allowlist lines added, mdtest assertions removed or edited (a bare `# error:` may become specific; a copy may go while a block with the same setup and code still asserts it), skips or xfails added, test functions removed |

CI runs the base branch's copy of the integrity check, so a pull request can't relax it.
The allowlist is empty: never add a line. A change to a guard file fails the check by
design and needs a maintainer to merge it.

Audit hooks are not a sandbox: code can bypass them
([`sys.addaudithook`](https://docs.python.org/3/library/sys.html#sys.addaudithook)).
They catch mistakes; review catches intent.
