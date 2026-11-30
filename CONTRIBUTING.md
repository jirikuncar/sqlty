# Contributing to SQLTy

Thanks for your interest. Bug reports, feature requests, docs fixes and code are
all welcome. By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

- Search [existing issues](https://github.com/jirikuncar/sqlty/issues) first.
- Open an issue before a large change, so the design can be agreed on before
  you write code.
- Report security vulnerabilities privately, see [SECURITY.md](SECURITY.md).

## Development

Setup, tests and architecture: [DEVELOPMENT.md](DEVELOPMENT.md).
Conventions for both humans and AI agents: [AGENTS.md](AGENTS.md).

```bash
uv sync --all-groups
uv run prek install
uv run pytest
```

## Pull requests

1. Fork the repository and create a branch from `main`.
2. Add tests. Every new feature or behavior change needs an mdtest in
   `tests/mdtest/`; user-visible behavior also belongs in `docs/`.
   CLI changes need a `trycmd` case in `rust/crates/sqlty-cli/tests/cli/`, or an e2e
   test in `tests/e2e/` for `breaking`, `complete` and `server`, which still run in
   Python. A change to how an operator, aggregate or JSON accessor is typed is an
   inference rule: follow
   [`rust/crates/sqlty-sql/rules/README.md`](rust/crates/sqlty-sql/rules/README.md).
3. Run `uv run prek run --all-files` and `uv run pytest`.
4. Keep the pull request focused on one change and describe what changed and why.
   Reference the issue it resolves (`Fixes #123`).
5. Fill in the pull request template, including the AI disclosure.

Reviewers apply [REVIEW.md](REVIEW.md). CI must pass before merge.

## AI-assisted contributions

SQLTy is developed with AI coding agents, and contributions made with them are
welcome under these rules:

- **Disclose it.** State in the pull request description which tool was used and
  for what (code, tests, docs, review). Add a `Co-Authored-By:` trailer to commits
  written with an agent. Autocomplete of single lines needs no disclosure.
- **You are the author.** You must understand, run and be able to explain every
  line you submit. Answer review comments yourself.
- **No unreviewed output.** Pull requests, issues and comments that are visibly
  unedited agent output may be closed without review.
- **Verify claims.** Behavior claims in descriptions and docs must be backed by
  tests or references, not by the agent's say-so.

## Lint rule defaults

A new rule ships on, so its check runs for everyone:

- `error` when it reports SQL or code that fails at runtime, such as a column the
  table does not have;
- `warn` otherwise, including a rule that reports SQL sqlty can't type: the user learns
  why a query is unchecked, and CI does not fail on sqlty's gaps.

It ships off only when it conflicts with an existing rule or a documented workflow,
and its rule page says which. `redundant-optional` and `redundant-literal` are off
because they reject the widened annotations of an expand and contract migration.

The default set changes only in a major version. Before 1.0.0, any minor version may
change it, and the release notes list each change.

## Releases

One run of the [Release workflow](.github/workflows/pypi.yml) by hand publishes a release
everywhere: the GitHub Release, PyPI (trusted publishing), npm, Homebrew and the VS Code
extension. The version comes from `rust/Cargo.toml` (`[workspace.package]`).

To release:

1. Write the release notes in `RELEASE_NOTES.md` (they name the release, as `sqlty X.Y.Z`)
   and set the version everywhere it is written (`rust/Cargo.toml` and `Cargo.lock`, the plugin
   manifests of `.claude-plugin/`, `.codex-plugin/` and `.cursor-plugin/`, and the `rev:` quoted
   in the docs and skills), and merge it:

   ```bash
   uv run python scripts/bump_version.py 0.4.0 --dry-run  # list the files it changes
   uv run python scripts/bump_version.py 0.4.0
   ```

   `test_every_place_has_the_release_version` fails while one of them disagrees. The plugin
   manifests keep `version`: Claude Code then offers an update on a release, not on every
   commit, which matches the skills to the `sqlty` users install, and
   `claude plugin validate --strict` passes. The VS Code extension takes its version from
   the release. `test_release_notes_are_for_this_version` fails until the notes name it.
2. Run the Release workflow on `main` by hand (`workflow_dispatch`). Pull requests
   build the Linux x86_64 wheel only when packaging changes, and a nightly run every wheel; this run builds every wheel and the sdist, installs each wheel on every supported Python, and publishes
   to TestPyPI. Install from there and run `sqlty version`.
3. Release, from the Actions tab or as an agent would:

   ```bash
   gh workflow run pypi.yml --ref main -f version=X.Y.Z
   ```

   It checks that `main` is at that version, reuses or builds everything, drafts the
   GitHub Release `vX.Y.Z` with the notes and the `sqlty-vet` archives (an immutable
   release takes assets only as a draft) and publishes it, then publishes PyPI, npm,
   Homebrew and the Go tag, starts the VS Code workflow and installs each to check it. A
   failed job re-runs on its own; a re-run of the release step finishes its draft.

Supporting a new CPython means adding it to `requires-python` and the classifiers in
`pyproject.toml`, the test matrix in `.github/workflows/tests.yml`, and the wheel
build in `.github/workflows/pypi.yml`. Dropping one removes it from the same places.
See [Supported Python versions](docs/installation.md#supported-python-versions).

## License

Contributions are licensed under the [MIT License](LICENSE).
