---
name: learn
description: Turns a SQLTy maintainer's review comments and corrections into gates, tests or rules so the same miss does not repeat. Use after a PR merges or after a correction in review.
metadata:
  internal: "true"
---

# Learn

Argument: a PR number, or `since <date>`.

1. Collect the maintainer's review comments (`gh api repos/jirikuncar/sqlty/pulls/N/comments`,
   `.../reviews`), commits pushed after the first review, and corrections given during the
   work. Skip bot and agent comments.
2. For each, find the earliest check that could catch its class: the edit hook, a lint or
   ratchet, a prek hook, a `check_spec.py` rule, a test, `bench-ci`, coverage. Write a line
   only when no machine can judge it, where [`make-rule`](../make-rule/SKILL.md) step 3 says.
3. Skip one-offs and taste. Sharpen an existing rule rather than adding a second.
4. Commit on `agents/learn-<pr>`: each new test fails without its fix; each rule is one line.
5. Push; open a PR only when asked.

Report: comment, lesson, where it now lives (path:line or test), and skipped comments with a reason.
