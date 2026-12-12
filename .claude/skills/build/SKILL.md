---
name: build
description: Implement an approved sqlty spec delta or a fix to the repository's standards from the first line - read the rules that apply, write the tests first, reuse what exists, keep the gates green while writing, then hand over to ship.
metadata:
  internal: "true"
---

# Build to the standards

Argument: the approved delta (branch or requirement identifiers) or an issue for a fix.
Review at the end confirms the work; this skill is where the standards get applied.

1. **Read the rules that apply.** [AGENTS.md "Standards come first"](../../../AGENTS.md#standards-come-first),
   the [REVIEW.md](../../../REVIEW.md) items for the area (Correctness, Tests, Best
   practices, Maintainability), the `.claude/rules/` file for each path you will touch, and
   the plan's budget. Write them as the branch's acceptance list in the plan, or in the first
   commit message when there is no plan: which hosts change, which inputs from
   "Every input is reachable" apply, the expected cost per query and how it scales.
2. **Find what exists.** For every scanner, helper, table or type you are about to write,
   search the workspace first (`rg` on the concept, the module that already parses the same
   syntax, the engine behind `sqlty-wasm`/`sqlty-ffi` for host code). Extend it instead of
   copying it; `check-duplicates` fails on a new copy of 25 tokens or more.
3. **Tests first.** One mdtest or crate test per requirement the delta cites, each check
   with a case it reports and one it accepts, plus the hostile inputs from step 1. Run them
   red.
4. **Write the code.** The edit hook checks each file as it is saved; fix what it reports
   before the next edit. Prefer the shapes the gates want from the start: a `match` or a
   lookup table over a chain, a struct over a sixth parameter, a `BTreeMap` or a sorted
   `Vec` where order reaches output, an absent key over `null`, a map keyed by what the
   code looks up over a scanned list.
5. **Keep it green.** After each step: affected tests,
   `make test-coverage PACKAGES="<changed packages>"` (`python scripts/ci_changes.py origin/main`
   lists them; a line no test runs is restructured, not excluded),
   `uv run prek run --from-ref origin/main --to-ref HEAD`, and `make bench-ab` when a check
   path changed.
6. **Hand over** to [`ship`](../ship/SKILL.md). If its review finds an Important that a
   gate could have caught, add that gate in the same branch ([`learn`](../learn/SKILL.md)).

Report: acceptance list with the check that proves each item, tests added (reported and
accepted cases), coverage and prek results, perf numbers when measured.
