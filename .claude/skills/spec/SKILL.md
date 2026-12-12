---
name: spec
description: Change SQLTy's specification before code - find the requirements an issue touches, write the spec delta with its mdtests, check it for conflicts, add a plan in plans/ for bigger work, then wait for the maintainer's approval. ship and fan-out check work against it.
metadata:
  internal: "true"
---

# Spec first

Argument: an issue number or a one-line goal. The specification and its conventions are
[spec/README.md](../../../spec/README.md).

0. **Standards.** Read [AGENTS.md "Standards come first"](../../../AGENTS.md#standards-come-first)
   and the REVIEW.md items of the area. The delta states what they ask of this change (which
   hosts, which hostile inputs, the cost per query), so the reviewers of the delta and the
   code judge one list.
1. **Find what it touches.** Read the issue and the code it touches. Search `spec/` for the
   area and for the rules, keys and mdtests involved; list the identifiers. A bug names the
   requirement the code breaks; with none, the spec has a gap and the fix adds one. Use
   `compare` when the design is open.
2. **Write the delta.** Edit `spec/`: add, modify or remove requirements. Each new or
   changed one cites the mdtest that will verify it (written out with its assertions:
   `# error:`, `-- columns:`, `# rewritten:`, edge cases and what must not change), or
   carries `Status: planned (<plan or issue>)`. Removed identifiers are never reused.
3. **Check for conflicts.** Run `uv run python scripts/check_spec.py`. Read every
   requirement in the same files that mentions the same rule, key, construct or host, and
   the ADRs they cite. List in the commit message: requirements added, changed, removed,
   and those read and still true. A contradiction is resolved by changing the older
   requirement in the same delta, or asked as a question; never left for code to decide.
   A known disagreement with today's code goes in `spec/divergences.md`.
4. **Plan bigger work.** When the change spans hosts, needs measurements or has stages,
   also write `plans/YYYY-MM-DD-<slug>.md` (date of writing) citing the identifiers:
   - **Hosts** - CLI, `sqlty server`, wasm playground, VS Code, ESLint, Go: which change
     and how they stay in agreement (`r[hosts.parity]`).
   - **Budget** - expected effect on per-query check time and scaling, and how it will be
     measured (`make bench-ab`).
   - **Out of scope**, **Risks**, **Open questions** (as a questionnaire).
5. **Stop for approval.** Commit the delta alone (`spec: ...`), with the plan if any, push,
   and stop. Implementation starts only after the maintainer approves the delta, with the
   [`build`](../build/SKILL.md) skill.
6. **When it ships**, the code passes every cited test, divergences it closes are deleted,
   and the plan is deleted (AGENTS.md); what is left moves to `plans/2026-02-13-future.md`
   or an issue.
