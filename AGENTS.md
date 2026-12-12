# AGENTS.md

Instructions for coding agents. Commands and architecture: [DEVELOPMENT.md](DEVELOPMENT.md).
Review: [REVIEW.md](REVIEW.md). Run Python through `uv`.

## Workflow

1. [`spec`](.claude/skills/spec/SKILL.md): edit `spec/` and its mdtests first, committed alone;
   wait for the maintainer's approval.
2. [`build`](.claude/skills/build/SKILL.md): implement the approved delta.
3. [`ship`](.claude/skills/ship/SKILL.md): sync, test, measure, review, push.

- A commit that changes code without a spec delta carries `Spec: none (<reason>)`
  (`check-spec`, `check_spec_first.py`).
- A fix starts with a test that fails without it; a behavior change gets an
  [mdtest](.claude/rules/mdtest.md).
- A plan lives in `plans/YYYY-MM-DD-<slug>.md` until it ships; then delete it and move what
  is left to `plans/2026-02-13-future.md` or an issue (`check_spec.py --shipped`).
- If a request reads two ways, state both readings and ask. If a simpler approach exists,
  say so.

## Code

Each rule names the gate that enforces it. Ratchets (`scripts/*-baseline.txt`) only fall.

- Write the minimum that solves the task: no options, abstractions or error handling
  that nothing needs.
- A special-case `if`, flag or `bool` parameter usually stands for a missing variant,
  type or pass: add that instead.
- Reuse what exists; SQL quotes, comments and placeholders live in `sqlty-sql`
  `placeholders.rs` (`check-duplicates`).
- At most five parameters per function; group the rest as `Settings` does (clippy
  `too_many_arguments`, ruff `PLR0913`).
- No conditional nested as the condition or branch of another; no chain of more than two
  conditions: use `match`, a lookup table or early returns (`check-conditionals`, clippy
  `excessive_nesting`, ruff `PLR0912`).
- Touch only what the task needs. Keep a changed function at one level of abstraction
  and its name true (clippy `too_many_lines`, ruff `PLR0915`).
- Remove what your change made unused; report other dead code.
- A bug found on the way gets its own commit and regression test first; CI red the change
  did not cause gets its own pull request.
- Output order never follows a hash (clippy `iter_over_hash_type`, `disallowed-methods`).
- No index, slice, `unreachable!` or truncating cast that input can break (clippy
  `indexing_slicing`, `string_slice`, `unreachable`, `cast_possible_truncation`).
- Fix the cause, not the warning: no new `noqa`, `type: ignore`, `#[allow]`,
  `coverage(off)`, `@ts-`, skip, `xfail` or `#[ignore]` (`check-escapes`).
- Each check has a case it reports and one it accepts; every new line runs in a test
  (`make test-coverage PACKAGES=<changed>`).
- Logic lives in the Rust engine. Go and TypeScript keep only what reads their own syntax
  and types ([adr/0024](adr/0024-host-code-stays-minimal.md)).
- No `Any` or `any`: use `object`, `unknown`, a `Protocol`, a type parameter or a named
  `cast`. An unavoidable site gets a row in [adr/0023](adr/0023-explicit-any.md) (ruff
  `ANN401`, `test_explicit_any`).
- No comments. A decision goes in [`adr/`](adr/README.md), a workaround in an issue
  (`check-comments`).
- A rule page's `order` sits in its group's block (`test_rule_docs`).

When a review finds a class no gate covers, add the gate ([`learn`](.claude/skills/learn/SKILL.md)).

## Hooks

- Claude Code runs `scripts/agent_check.py` on each edited file and
  `scripts/agent_stop.py` (prek on changed files) before a turn ends.
- Other agents run `uv run prek run --files <path>` after each file.

## Check budget

[spec/perf.md](spec/perf.md) blocks work and review: SQL inference under 100 µs per query,
Python inference faster than `ruff check` per file, cost linear in input size. How to
measure: [performance](.claude/rules/performance.md).

## Done

- The code does what `spec/` says; no new divergence.
- `uv run prek run --from-ref origin/main --to-ref HEAD` passes.
- The check budget holds, measured.
- A separate agent reviewed the branch with the [`review`](.claude/skills/review/SKILL.md)
  skill, given only the branch name.

## Invariants

- `SQL[T]` is a `str` subclass.
- `rewrite` and `strip` edit only the `SQL[T]()` wrapper and import lines
  ([sql-marker](.claude/rules/sql-marker.md)).
- Keep the trust boundaries of [THREAT_MODEL.md](THREAT_MODEL.md).

## No exec

`check` never executes, evaluates or imports what a checked file names.
`tests/no_exec_allowlist.txt` stays empty. Guards: [no-exec](.claude/rules/no-exec.md).

## Git

- Never force-push, `--force-with-lease` included.
- Stage named paths; never `git add -A`.
- Every commit has a `Co-Authored-By:` trailer naming the agent; a pull request names the
  agent and what it did ([CONTRIBUTING.md](CONTRIBUTING.md#ai-assisted-contributions)).
- `.claude/skills/` is internal; `skills/` ships to users.

## Topic rules

Claude Code loads these with matching files; other agents read the one that fits.

| Rule | When |
|------|------|
| [writing-tests](.claude/rules/writing-tests.md) | Python and Rust tests |
| [mdtest](.claude/rules/mdtest.md) | mdtests |
| [sql-marker](.claude/rules/sql-marker.md) | SQL strings in tests, docs or examples |
| [performance](.claude/rules/performance.md) | Rust check paths, benchmarks |
| [no-exec](.claude/rules/no-exec.md) | `src/sqlty`, tests, the harness |
| [inference-rules](.claude/rules/inference-rules.md) | Typing an operator, function or aggregate |
| [completion-budget](.claude/rules/completion-budget.md) | Completion, hover, catalog index, language server |
| [documentation](.claude/rules/documentation.md) | Docstrings, `--help`, README, `docs/` |
| [type-checkers](.claude/rules/type-checkers.md) | mypy, ty and pyright |
| [agent-skills](.claude/rules/agent-skills.md) | The shipped `skills/` |

Agent files stay small: AGENTS.md and each rule under 200 lines, each `SKILL.md` under 500
lines with a description of at most 1,024 characters (`test_agent_instructions_fit_*`, `test_skills_fit_the_recommended_size`).
