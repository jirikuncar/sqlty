# SQLTy specification

What SQLTy does and must keep doing, in testable requirements. Every issue, feature and
bug fix changes this specification first, is checked against it for conflicts, and only
then is implemented.

| File | Covers |
|------|--------|
| [core.md](core.md) | Purpose, inputs, invariants every surface keeps |
| [sql.md](sql.md) | SQL analysis: dialects, schemas, placeholders, types, nullability, limits |
| [diagnostics.md](diagnostics.md) | Rules, severities, suppression, baselines, fixes, migrations and `breaking` |
| [config.md](config.md) | Where settings come from and how they combine |
| [perf.md](perf.md) | Performance objectives and how they are measured |
| [cli.md](cli.md) | The `sqlty` command line and the shipped agent skills |
| [editor.md](editor.md) | Language server, VS Code and the playground |
| [hosts/README.md](hosts/README.md) | Division of work between engine and hosts, parity, WebAssembly and the service |
| [hosts/python.md](hosts/python.md) | Python: queries in source, `SQL[R, P]`, row types, helpers, rewrite, strip, codec, public API |
| [hosts/go.md](hosts/go.md) | Go: `sqlty-vet` |
| [hosts/typescript.md](hosts/typescript.md) | TypeScript and JavaScript: the ESLint plugin |
| [divergences.md](divergences.md) | Where the code, docs or records and this specification disagree today |

## Sources

The structure borrows from published spec-driven workflows; each claim below was checked
against the linked page.

- [Rust Reference rules](https://rust-lang.github.io/reference/dev-guide/rules/index.html):
  each clause carries an identifier line such as r[array.repeat.zero], so clauses can be
  linked and tied to the test suite
  ([mdbook-spec](https://rust-lang.github.io/reference/dev-guide/tooling/mdbook-spec.html)
  generates the links to tests and a test summary).
- [OpenSpec](https://github.com/Fission-AI/OpenSpec): living specs next to in-flight
  changes; a change is a delta of `ADDED`, `MODIFIED` and `REMOVED` requirements written
  with MUST, SHALL, SHOULD and MAY, each with testable scenarios, merged into the specs when
  the change is archived.
- [GitHub Spec Kit](https://github.github.com/spec-kit/reference/agentic-sdd.html):
  constitution, specify, clarify, plan, tasks, implement; `/speckit.analyze` reads spec,
  plan and tasks and reports inconsistencies, gaps and ambiguities without editing files.
- [Kiro specs](https://kiro.dev/docs/specs/concepts): `requirements.md` in EARS form
  (`WHEN <condition> THE SYSTEM SHALL <behavior>`), `design.md`, `tasks.md`.
- [Tessl spec-as-source](https://tessl.io/registry/spec-driven-development/spec-as-source/3.1.1/files/rules/spec-as-source.md):
  each requirement names the test that verifies it; a requirement without one is treated as
  worse than a failing test, and CI fails when spec, code and tests diverge.
- [Python typing specification](https://typing.python.org/en/latest/spec/meta.html): a
  substantive change is a pull request that updates the spec and, where relevant, the
  conformance suite, decided by the Typing Council.

What SQLTy takes: Rust Reference identifiers, OpenSpec's keywords and deltas, Tessl's
mandatory test links, Spec Kit's read-only consistency analysis, and the typing spec's rule
that spec and conformance tests change in the same pull request. SQLTy's conformance suite
already exists: the mdtests in `tests/mdtest/` and the examples in `docs/`.

## Conventions

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are to be interpreted as described
in [BCP 14](https://www.rfc-editor.org/info/bcp14) (RFC 2119, RFC 8174) when, and only when,
they appear in all capitals.

A requirement is a paragraph after an identifier line:

```text
r[sql.placeholders.unknown-type]
A placeholder MUST be read as a value of unknown type, so it never stops inference.
Verified by: tests/mdtest/type_inference/placeholders.md
```

- The identifier is lowercase, dot-separated from general to specific, unique across
  `spec/`, and never reused once removed.
- `Verified by:` lists repository paths (a file, or `file::test_name` for a test function)
  that fail when the requirement breaks. Prefer an mdtest.
- A requirement without a test carries `Status: planned` (with the plan or issue that
  will add it) or `Status: divergent` (with the divergence `D<n>` that explains it).
- Normative text is the requirement paragraphs and the documents they incorporate by
  reference: rule pages in `docs/reference/rules/`, the generated tables in
  `docs/reference/configuration.md` and `docs/reference/cli.md`, and the records in
  `adr/`. Everything else is informative.
- Where a requirement and an ADR disagree, the requirement wins and the ADR is amended in
  the same change, or the disagreement is listed in [divergences.md](divergences.md).

`scripts/check_spec.py` (prek hook `check-spec`) fails when an identifier repeats, a
`Verified by:` path or test does not exist, a requirement has neither a test nor a status,
a divergence is referenced but not listed (or listed but unreferenced), a line starting
with `r[` is not a valid identifier, or a lint rule group, configuration key, CLI command
or WebAssembly operation exists in the code or reference docs without being named in the
requirement that lists them (`diagnostics.rules.groups`, `config.keys`,
`cli.commands`, `hosts.wasm.protocol`). With `--shipped` it lists the plans in `plans/`
whose cited requirements all have tests and none is planned or divergent: `ship` deletes
them once the branch passes those tests.

## Changing SQLTy

Every issue, feature or bug fix follows these steps ([`spec` skill](../.claude/skills/spec/SKILL.md)):

1. **Find the requirements it touches.** Search `spec/` for the area and for identifiers
   the issue's mdtests or rules already cite. A bug is a gap between a requirement and the
   code: name the requirement. If none states the expected behavior, the spec has a gap and
   the fix adds one.
2. **Write the delta first.** On the branch, edit `spec/`: add, modify or remove
   requirements, each with the mdtest that will verify it (written out, failing) or
   `Status: planned`. Commit it alone as `spec: ...`. Bigger work also gets a plan in
   `plans/` that cites the identifiers.
3. **Check for conflicts.** Run `uv run python scripts/check_spec.py`. Then read every
   requirement in the same area and every ADR the change touches, and answer in the pull
   request: which requirements change, which stay true, and that no remaining one
   contradicts the new text. A contradiction is resolved in the spec (modify or remove the
   older requirement) before code is written, never by an exception in code.
4. **Get the delta approved.** Behavior changes, new rules, new config keys and changed
   defaults wait for the maintainer's approval of the spec commit.
5. **Implement** until every new `Verified by:` passes and the
   [performance objectives](perf.md) hold.
6. **Close divergences.** A change that makes code match a divergent requirement removes
   its `D<n>` entry and the `Status: divergent` line in the same pull request.

Review checks the same: a behavior change without a spec change, or a spec change that
leaves a contradicting requirement, is Important ([REVIEW.md](../REVIEW.md)).
