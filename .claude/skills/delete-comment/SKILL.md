---
name: delete-comment
description: Delete sqlty code comments, doc comments and docstrings - classify each as tautology, stale, excuse or decision record, delete it, file an issue per excuse, move decisions into adr/, lower scripts/comment-baseline.txt.
metadata:
  internal: "true"
---

# Delete comments

Argument: paths or `all` (every file in `scripts/comment-baseline.txt`).

Code says what it does; names and types say what it is. A comment either repeats that,
has gone wrong, hides a hack, or records a decision the code cannot show.

## 1. List

```bash
uv run python scripts/check_comments.py --list   # path:line: first line, every counted comment
```

Counted: `#`, `//`, `/* */`, and doc comments and docstrings outside the public docs.
Not counted: tool directives (`# type:`, `# noqa`, `// SAFETY:`, `//go:`, `// eslint-`),
and the public docs of what sqlty ships: the `sqlty` Python API, `pub` Rust items,
`--help` text, npm type declarations, exported Go names.

## 2. Classify

Group consecutive comment lines into one block. Read the code under each block, grep
the names it mentions. One label per block; when mixed, the first that applies:

| Label | When | Action |
|-------|------|--------|
| keep | A tool or test reads it: doctest (`>>>`, a Rust code fence), generator header, PEP 723 block; or it is in a no-exec guard file (`GUARD` in `scripts/check_no_exec_harness.py`), which only a maintainer changes | Leave it |
| excuse | Admits a workaround, TODO, known gap, "for now", an upstream bug the code bends around | Delete; file an issue |
| decision | A chosen alternative and why: numbers, spec, security boundary, cross-file invariant | Delete; add to an ADR |
| stale | Names code, behaviour or tools that no longer match | Delete |
| tautology | Repeats names, types, signatures, or what the lines visibly do | Delete |

Be strict: most comments are tautologies. For many files, fan out one agent per ~100
blocks with this table and have each write `{id, category, reason, issue_title,
issue_body, adr_topic, adr_text}` lines; read the excuses and decisions yourself.

## 3. Act

- Delete. A Python body left empty gets `...`. Remove blank lines the deletion leaves
  after an opening line.
- Excuse: one issue per hack (group blocks that share it), linking each `path:line` at the
  commit before the deletion, with what a fix looks like. Check `gh api` issue search first.
- Decision: append to the matching `adr/NNNN-<topic>.md` (see `adr/README.md`), or start
  the next number. Context, decision, consequences; link the code it governs.
- Public docs: fix stale ones, and make each say what problem the item solves, not what
  its signature already says.

## 4. Verify

```bash
uv run python scripts/check_comments.py   # lowers the baseline; stage it
cargo fmt --all --manifest-path rust/Cargo.toml && uv run ruff format <changed .py files>
```

Then clippy (`missing_docs` needs docs on `pub` items), affected tests, coverage, and the
`review` skill on the branch. Never raise a count in `scripts/comment-baseline.txt`: the
script fails a row above origin/main's, or a higher total. A renamed file takes its old
row under the new path.
