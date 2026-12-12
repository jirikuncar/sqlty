---
name: make-rule
description: Turns a standard the SQLTy maintainer states into an enforced rule - a gate where a machine can check it, one line in AGENTS.md or REVIEW.md otherwise - then tells the work in progress.
metadata:
  internal: "true"
---

# Make a rule

Argument: the rule as stated.

1. Make it measurable: the number, the command that checks it, the source of the number.
2. Gate it as early as it can run: `scripts/agent_check.py` when fast, else a lint, prek hook,
   test or `bench-ci` budget. If main fails it, ratchet it with a per-file baseline
   (`scripts/clippy-baseline.txt` shows how).
3. Write it once: AGENTS.md "Code" with its gate when it shapes all code; a
   `.claude/rules/` file scoped by `paths` when only some files need it; REVIEW.md when only a
   reviewer can judge it.
4. Commit on `agents/<rule>` and push.
5. Tell the work in progress (threads, sessions, open PRs) in one paragraph.

Report: the rule, where it lives, its gate, current numbers against the limit.
