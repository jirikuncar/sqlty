---
name: build
description: Implements an approved SQLTy spec delta or a standards fix - reads the rules that apply, writes the tests first, reuses existing code, keeps the gates green, then hands over to ship.
metadata:
  internal: "true"
---

# Build

Argument: the approved delta (branch or requirement identifiers) or an issue.

1. **Rules.** Read AGENTS.md "Code", the REVIEW.md sections of the area, the
   `.claude/rules/` file of each path you touch, and the plan's budget. List in the plan, or
   in the first commit message: the hosts that change, the REVIEW.md "Inputs" that apply,
   and the expected cost per query.
2. **Reuse.** Before writing a scanner, helper, table or type, search for one (`rg` on the
   concept, the module that parses the same syntax, the engine behind `sqlty-wasm` and
   `sqlty-ffi`). Extend it.
3. **Tests first.** One mdtest or crate test per cited requirement, with a reported and an
   accepted case and the inputs from step 1. Run them red.
4. **Code.** Fix what the edit hook reports before the next edit. Start from the shapes the
   gates accept: `match` or a table over a chain, a struct over a sixth parameter, a
   `BTreeMap` or sorted `Vec` where order reaches output, a map keyed by what is looked up.
5. **Green.** After each step: affected tests, `make test-coverage PACKAGES="<changed>"`
   (`python scripts/ci_changes.py origin/main` lists them),
   `uv run prek run --from-ref origin/main --to-ref HEAD`, and `make bench-ab` when a check
   path changed.
6. **Hand over** to [`ship`](../ship/SKILL.md).

Report: each planned item with the check that proves it, tests added, coverage, prek, perf
numbers when measured.
