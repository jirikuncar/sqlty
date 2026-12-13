---
name: spec
description: Changes SQLTy's specification before code - finds the requirements an issue touches, writes the spec delta with its mdtests, checks it for conflicts, adds a plan for bigger work, then waits for the maintainer's approval.
metadata:
  internal: "true"
---

# Spec

Argument: an issue number or a one-line goal. Conventions: [spec/README.md](../../../spec/README.md).

1. **Find.** Read the issue and the code. Search `spec/` for the area, rules, keys and
   mdtests involved; list the identifiers. A bug names the requirement the code breaks;
   with none, the fix adds one. Use `compare` when the design is open.
2. **Write.** Add, change or remove requirements. Each new or changed one cites the mdtest
   that will verify it, written out with its assertions and edge cases, or carries
   `Status: planned (<plan or issue>)`. Never reuse a removed identifier. State the hosts
   (REVIEW.md "Parity"), the hostile inputs (REVIEW.md "Inputs") and the cost per query
   (`spec/perf.md`) of the change.
3. **Check.** Run `uv run python scripts/check_spec.py`. Read every requirement in the same
   files about the same rule, key, construct or host, and the ADRs they cite. Resolve a
   contradiction in the delta or ask; never leave it to code. A known disagreement between
   the spec and today's code goes in `spec/divergences.md`. List requirements added, changed, removed and read in
   the commit message.
4. **Plan.** When the change spans hosts, needs measurement or has stages, write
   `plans/YYYY-MM-DD-<slug>.md` citing the identifiers: hosts and how they agree
   (`r[hosts.parity]`), expected cost and how `make bench-ab` measures it, out of scope,
   risks, open questions as a questionnaire.
5. **Stop.** Commit the delta alone (`spec: ...`) with the plan, if any, push, and wait.
   Then implement with [`build`](../build/SKILL.md).
