---
name: review
description: Reviews a SQLTy branch or pull request against REVIEW.md, given only the branch name. Use for self-review before asking a human, or when asked to review a branch, diff or PR.
metadata:
  internal: "true"
---

# Review

Argument: a branch name. Do not accept the author's summary; check it.

## 1. Scope

```bash
git fetch origin +refs/heads/main:refs/remotes/origin/main "+refs/heads/$branch:refs/remotes/origin/$branch"
git switch "$branch"
base=$(git merge-base origin/main HEAD)
git log --oneline "$base"..HEAD
git diff --stat "$base"
git status --short
uv run prek run --from-ref "$base" --to-ref HEAD
```

Quote a failing gate; do not restate it. Read [REVIEW.md](../../../REVIEW.md), the branch's
plan in `plans/`, the issue it fixes, and every `spec/` requirement in the area of the change.

## 2. Read

- Read each changed function whole, with its callers, its other hosts, and its version at
  `$base`.
- For each added `Any`, `any` or `cast`, try the real type and run the type checkers.

## 3. Break it

For each REVIEW.md "Correctness" item that applies, write the breaking input and run it:

```bash
(cd rust && MDTEST_FILTER=<area>/<file> cargo test -p sqlty-python --test mdtest)
uv run pytest tests/<file>.py -k <name>
(cd rust && cargo test -p <crate> <name>)
uv run sqlty check <dir>
```

On a check path, measure as [performance](../../rules/performance.md) says, even when the
author claims no speedup. Put scratch inputs in a temp dir. Check the numbers and claims in
commits and the PR body against what you ran.

## 4. Report

Do not edit the branch. Most severe first:

```text
Important | Nit | Unverified  path:line  one-sentence defect
  Input:  the source, settings or command
  Got:    what happens   Expected: what should
  Fix:    the smallest change
  Gate:   the check that would have caught it, or none
```

End with one line on what you checked and found fine.
