---
name: review
description: Review a SQLTy branch or pull request for correctness and best practices, applying REVIEW.md. Use for self-review before asking a human, or when asked to review a branch, diff or PR.
metadata:
  internal: "true"
---

# Review a SQLTy branch

Review is the final check, not where standards get applied: the gates in
[AGENTS.md "Standards come first"](../../../AGENTS.md#standards-come-first) ran while the
code was written. Run `uv run prek run --from-ref "$base" --to-ref HEAD` first and report a
failing gate as Important without repeating what it says.

Review as someone who did not write the change. Take the branch name, not the
author's summary of it: an agent handed a conclusion tends to confirm it.

## 1. Scope

```bash
git fetch origin +refs/heads/main:refs/remotes/origin/main "+refs/heads/$branch:refs/remotes/origin/$branch"
git switch "$branch"
base=$(git merge-base origin/main HEAD)
git log --oneline "$base"..HEAD
git diff --stat "$base"
git status --short   # nothing untracked or unstaged may hide in the review
```

Read [REVIEW.md](../../../REVIEW.md), the plan in `plans/` the branch follows, the
issue it fixes, and the requirements in `spec/` the change touches: the branch's own spec
delta and every requirement in the same area. Behavior the diff adds or changes that no
requirement states, or that a remaining requirement contradicts, is Important. Flag files that should not be in the diff (build output,
`rust/target*`, `.so`, `.wasm`, lockfile churn unrelated to the change).

## 2. Read

For each `Any`, `any` or `cast` the diff adds, try the real type (`object`, `unknown`, a
`Protocol`, a type parameter) and run the type checkers; report the ones that pass
(REVIEW.md "No `Any`").

For each line the diff adds under `go/`, `npm/`, `editors/` or `docs/assets/playground/`, ask
whether another host needs it too; if so it belongs in Rust (REVIEW.md "Rust, not hosts").

Read each changed function whole, with its callers and the other hosts of the same
behavior (`sqlty-cli`, `sqlty-project`, `sqlty-lsp`, `sqlty-wasm`, `sqlty-ffi` and `go/`, `editors/vscode`). A diff hides the code it did not touch but should have.
Read the same functions at `$base` too: does the change fit their structure or bend it
(REVIEW.md "Maintainability")?

## 3. Try to break it

For every REVIEW.md "Correctness" item that applies, write the input that would
break the change and run it:

```bash
(cd rust && MDTEST_FILTER=<area>/<file> cargo test -p sqlty-python --test mdtest)  # one mdtest file
uv run pytest tests/<file>.py -k <name>                   # one test
(cd rust && cargo test -p <crate> <name>)                 # one Rust test
uv run sqlty check <dir>                                  # end to end
```

For a change on a check path, run `make bench-ci` (the SQL and Python inference
budgets) and time the input it touches at 1x, 2x, ... 32x: the time may at most double
per step (AGENTS.md "Check budget"). A new field, allocation or clone on a check path
gets `make bench-ab` (CPU and RSS against the merge base), even when the author did not
claim a speedup.
Put scratch inputs in a temp dir, never in the repo. Run only affected tests; the
author runs the full suite and coverage. Check the claims in commit messages and
the PR body (numbers, "identical output", "no behavior change") against what you
ran.

## 4. Report

Do not edit the branch. Report findings ranked most severe first:

```text
Important | Nit | Unverified  path:line  one-sentence defect
  Input:  the source, settings or command
  Got:    what happens   Expected: what should
  Fix:    the smallest change, reusing existing code where possible
```

Severity and limits follow REVIEW.md. For each finding add `Gate:` with the check that
could have caught it earlier (a lint, hook, test, `check_spec.py` rule or a row of
AGENTS.md "Standards come first"), or `none`. Say in one line what you checked and found
fine, so the author knows what the review covered.
