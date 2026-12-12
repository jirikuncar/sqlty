---
name: ship
description: Finishes a SQLTy branch - merges latest main, runs affected tests, fuzzes, measures against the check budget, has a separate agent review it, and pushes. Opens a PR only when called with `pr`.
metadata:
  internal: "true"
---

# Ship

Arguments: `pr` opens a pull request; `no-fuzz`, `no-perf` skip a step (say why).

1. **Spec.** `uv run python scripts/check_spec_first.py origin/main` and
   `uv run python scripts/check_spec.py` pass; each added or changed requirement has a
   passing test; closed divergences are deleted. Check the work against the plan's examples
   and budget; a finished plan follows AGENTS.md "Workflow".
2. **Sync.** `git fetch origin +refs/heads/main:refs/remotes/origin/main`, list what merged
   since the branch point, and merge it.
3. **Test.** Affected tests only, then the AGENTS.md "Done" checks and coverage of the
   changed packages.
4. **Fuzz.** For parser, rule or input changes, run the properties and cargo-fuzz
   ([DEVELOPMENT.md](../../../DEVELOPMENT.md#fuzzing)) with the REVIEW.md "Inputs" at their
   extremes: deep nesting, huge files, many tables, params and columns, odd Unicode. Each
   crash or mismatch gets a regression test.
5. **Measure.** `make bench-ab ARGS="--scale 1,4"` and `make bench-ci`. Block on a breach of
   `spec/perf.md` or CPU or RSS beyond noise.
6. **Review.** A separate agent runs [`review`](../review/SKILL.md) with the branch name.
   Fix each Important; list skipped findings with a reason; add the gate a finding names
   as missing ([`learn`](../learn/SKILL.md)).
7. **Push.** Stage named paths, check `git status`, commit, `git push -u origin <branch>`.
8. **PR** (only with `pr`). Mirror the template, disclose the agent, assign the requester,
   watch CI and reviews. While auto-merge is on, update the branch with
   `gh api -X PUT repos/jirikuncar/sqlty/pulls/N/update-branch`.

Report: commit, what main brought, tests, fuzz result, perf table, review findings fixed
and skipped with their gates, PR link.
