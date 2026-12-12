# AGENTS.md — Development conventions for AI agents and contributors

Use `uv` for all Python commands. Setup, test and build commands and the
architecture live in [DEVELOPMENT.md](DEVELOPMENT.md); review rules in [REVIEW.md](REVIEW.md).

## How to work

Four rules, from [andrej-karpathy-skills](https://github.com/multica-ai/andrej-karpathy-skills).
They bias toward caution over speed; for trivial tasks, use judgment.

### 1. Think before coding

Don't assume. Don't hide confusion. Surface tradeoffs.

- State your assumptions. If uncertain, ask.
- If a request reads more than one way, present the readings; don't pick silently.
- If a simpler approach exists, say so. Push back when warranted.
- Spec first: [`spec/`](spec/README.md) says what sqlty does. An issue, feature or bug fix
  names the requirements it touches, edits `spec/` first (the delta with its mdtests,
  committed alone), runs `scripts/check_spec.py`, resolves any contradiction in the spec,
  and waits for approval of the delta before code ([`spec` skill](.claude/skills/spec/SKILL.md)),
  then implements it with the [`build` skill](.claude/skills/build/SKILL.md).
- A plan goes in `plans/YYYY-MM-DD-<slug>.md`; delete it once shipped and move what is
  left to `plans/2026-02-13-future.md` or an issue.

### 2. Simplicity first

Minimum code that solves the problem. Nothing speculative.

- No features, options or configurability beyond what was asked.
- No abstraction for single-use code; no error handling for states input cannot reach.
- If 200 lines could be 50, rewrite them.
- A new `if` for a special case may stand for a missing variant, type or pass. Fix the
  cause where it arises rather than adding a flag, a boolean parameter or a caller check.
- Public functions take at most five parameters; group the rest (as `Settings` does).
- No conditional (`if`/`else` or ternary) that is the whole condition or branch of another,
  and no `if`/`else if` chain, or `match` of only `_` guards, of more than two conditions: use
  a `match` on the value, a lookup table or early returns (`scripts/check_conditionals.py`).

### 3. Surgical changes

Touch only what you must. Clean up only your own mess.

- Don't improve adjacent code, comments or formatting; match the existing style.
- Within a function you change, keep one level of abstraction (clippy `too_many_lines` over
  100, ruff `PLR0915`) and a name that says what it does. Rename or move it only when your
  change makes the name or home wrong.
- Remove what your change made unused. Mention unrelated dead code; don't delete it.
- A bug found on the way gets its own commit with a regression test, before the
  refactor or speedup that exposed it. CI red that the
  change did not cause is fixed in a separate pull request.

Every changed line should trace to the request.

### 4. Goal-driven execution

Define success criteria. Loop until verified.

- A fix starts with a test that reproduces it; a feature with a test that specifies it.
  Every behavior change gets an [mdtest](.claude/rules/mdtest.md).
- For multi-step work, state each step with its check.
- Run `uv run prek run --all-files` before every commit and fix what it reports
  ([hooks](DEVELOPMENT.md#hooks)).
- Done means: the code does what `spec/` says (no new divergence), prek passes, the
  [performance objectives](#check-budget) hold (measured, not assumed), and a separate
  agent has reviewed the branch with the [`review` skill](.claude/skills/review/SKILL.md),
  given the branch name only. Review confirms; it is not where standards get applied.

## Standards come first

Write code that meets these from its first line. Each row is a finding reviews kept
making, with the earliest check that now catches it; the edit hook
(`scripts/agent_check.py`, [hooks](DEVELOPMENT.md#hooks)) runs after every edit, and the stop
hook (`scripts/agent_stop.py`) runs all commit hooks before a turn ends.

| Standard | Caught by |
|----------|-----------|
| Flat branches (Simplicity first) | edit hook, `check-conditionals`, clippy `excessive_nesting` (over six), ruff `PLR0912`, `PLR0915` |
| Reuse what exists: search before writing a scanner, helper or table (SQL quotes, comments and placeholders: `sqlty-sql` `placeholders.rs`) | edit hook, `check-duplicates` (not tests, examples or `scripts/`) |
| At most five parameters | clippy `too_many_arguments`, ruff `PLR0913` (not `tests/`, `scripts/`) |
| Output order never follows a `HashMap` or `HashSet` | clippy `iter_over_hash_type`, `disallowed-methods` (`iter`, `keys`, `values`, `drain`) |
| No index or slice that can panic on input: `.get()`, `split_at_checked`; no `unreachable!`; no silent truncating cast | clippy `indexing_slicing`, `string_slice`, `unreachable`, `cast_possible_truncation` |
| No comments | edit hook, `check-comments` |
| Fix the cause, not the warning: no new `# noqa`, `# type: ignore`, `#[allow]`, `coverage(off)`, `@ts-` escape, skip, `xfail` or `#[ignore]` | edit hook, `check-escapes` (not `scripts/`) |
| Spec delta before code; a shipped plan is deleted | `check-spec`; `check_spec_first.py` (a spec-only commit before code, or a `Spec: none (<reason>)` trailer) in CI and `ship`; `check_spec.py --shipped` in `ship` |
| Each check has a case it reports and one it accepts; every new line runs in a test written with it | `make test-coverage PACKAGES=<changed>` before review |
| A rule page's `order` sits in its group's block | `test_rule_docs` |
| An optional key of a JSON answer is left out, not `null` | review |
| Linear cost within the [check budget](#check-budget) | `make bench-ab`, `bench-ci` |

`check_clippy.py`, `check_comments.py` and `check_escapes.py` keep per-file baselines that may only fall. When a
review finds a class no row covers, add the gate or the row ([`learn`](.claude/skills/learn/SKILL.md)),
not only the fix.

## Check budget

Performance objectives, blocking in work and review:

- SQL type inference (`analyze_select` + `analyze_params`, one parse in `analyze_query`)
  takes under 100 µs per query, the time a database round trip takes.
- Python type inference (`check_source` minus its SQL time), averaged per file, is faster
  than single-threaded `ruff check` on the same files.
- Performance scales at worst linearly with input size.

| Inference | Measured as | Budget | Guarded by |
|-----------|-------------|--------|------------|
| SQL, per query | `analyze_query`: one parse typed for columns and parameters, schema loaded | 100 µs | `bench-ci` (fails) |
| Python, per file | `check_source` minus the SQL of its queries, schema loaded | `ruff check` per file | `bench-ci` `python_us_per_file` mean (fails) |

How to measure, and why 100 µs: [performance](.claude/rules/performance.md).

## Invariants

- `SQL[T]` is a `str` subclass. It works anywhere a string works.
- `rewrite`/`strip` edit only the `SQL[T]()` wrapper and import lines, never string
  content; see [sql-marker](.claude/rules/sql-marker.md) for the `--sql\n` marker.
- [THREAT_MODEL.md](THREAT_MODEL.md) lists the trust boundaries a change must keep.

## No exec

`check` reads row types from source. It never executes, evaluates or imports what a
checked file names, so checking an untrusted pull request is safe. The allowlist
`tests/no_exec_allowlist.txt` is empty: never add a line. The harness: [no-exec](.claude/rules/no-exec.md).

## Repository

- No code comments. A decision the code cannot show goes in [`adr/`](adr/README.md), a hack in
  an issue; public docs say what problem the item solves. `scripts/check_comments.py` lets a
  file's count in `scripts/comment-baseline.txt` only fall ([`delete-comment`](.claude/skills/delete-comment/SKILL.md)).
- Logic lives in the Rust engine, so every host shares it. Go and TypeScript or JavaScript
  keep only what needs their language, mostly reading its syntax and types
  ([adr/0024](adr/0024-host-code-stays-minimal.md)).
- No `Any` in Python or `any` in TypeScript that a type checker reads: use `object`/`unknown`,
  a `Protocol`, a type parameter or a named `cast`. A site with no alternative gets a row in
  [adr/0023](adr/0023-explicit-any.md) (`tests/test_explicit_any.py`; ruff `ANN401` on every edit).
- Never force-push, `--force-with-lease` included: resolve a rejected push without
  rewriting remote history.
- Follow the [AI-assisted contributions](CONTRIBUTING.md#ai-assisted-contributions)
  policy: a `Co-Authored-By:` trailer naming the agent on every commit, and the agent
  and its use in the pull request description.
- `.claude/skills/` is for contributors and not shipped, unlike `skills/`.
- This file and each `.claude/rules/` file stay under 200 lines, the
  [recommended size](https://code.claude.com/docs/en/memory#write-effective-instructions)
  (`test_agent_instructions_fit_the_recommended_size`). A topic only some files need
  goes in a rule scoped to those `paths`.

## Topic rules

Claude Code loads these when it reads a matching file; other agents read the one that
fits before editing there.

| Rule | When |
|------|------|
| [writing-tests](.claude/rules/writing-tests.md) | Python and Rust tests |
| [mdtest](.claude/rules/mdtest.md) | Writing or changing an mdtest |
| [sql-marker](.claude/rules/sql-marker.md) | Writing SQL strings in tests, docs or examples |
| [performance](.claude/rules/performance.md) | Rust check paths, benchmarks |
| [no-exec](.claude/rules/no-exec.md) | `src/sqlty`, tests, the harness |
| [inference-rules](.claude/rules/inference-rules.md) | Typing an operator, function or aggregate; the function catalog |
| [completion-budget](.claude/rules/completion-budget.md) | Completion, hover, catalog index, language server |
| [documentation](.claude/rules/documentation.md) | Docstrings, `--help`, README, `docs/` |
| [type-checkers](.claude/rules/type-checkers.md) | mypy, ty and pyright on `src/sqlty` and examples |
| [agent-skills](.claude/rules/agent-skills.md) | The shipped `skills/` |
