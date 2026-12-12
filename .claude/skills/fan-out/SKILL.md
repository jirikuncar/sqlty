---
name: fan-out
description: Splits a batch of findings or a large SQLTy change into parallel work - architect, coder and integrator agents that measure and reject regressions, or one thread or session per finding.
metadata:
  internal: "true"
---

# Fan out

Arguments: `agents` (default) or `threads`.

## agents

- **Architect** (strongest model): splits the approved delta and plan into small
  independent tasks with acceptance criteria, files, tests and expected perf effect. Writes
  no code.
- **Coders** (fast model): one task each with [`build`](../build/SKILL.md), branch
  `<area>/<task>` in its own worktree, affected tests only, no PRs. A failed gate returns the
  task to its coder.
- **Integrator**: merges task branches one at a time into `<area>/integration` and runs
  `make bench-ab` against main after each. Rejects a task that changes output, regresses CPU,
  wall or RSS beyond noise, or breaches `spec/perf.md`, and returns it with the numbers.

Each brief starts with AGENTS.md, the REVIEW.md sections of the area, and cargo target dirs
under `rust/target/`.

## threads

One thread or session per finding, titled by its goal, briefed with the finding, evidence,
files and the rules above, and asked to report back when a branch is ready. Track finding,
owner and state here; do not do the work here.

Report: per task merged, rejected (why) or skipped; the final A/B against main; branches
ready for a PR.
