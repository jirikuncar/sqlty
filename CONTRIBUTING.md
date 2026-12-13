# Contributing to SQLTy

Thanks for your interest. Bug reports, feature requests, docs fixes and code are
all welcome. By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

- Search [existing issues](https://github.com/jirikuncar/sqlty/issues) first.
- Open an issue before a large change, so the design can be agreed on before
  you write code.
- Report security vulnerabilities privately, see [SECURITY.md](SECURITY.md).

## Development

Setup, tests, architecture and the hooks that enforce the code conventions:
[DEVELOPMENT.md](DEVELOPMENT.md).

```bash
uv sync --all-groups
uv run prek install
uv run pytest
```

## Driver support

Maintainers of a database driver add or correct its support with one definition file and
its tests: [Contributing a driver](rust/crates/sqlty-drivers/drivers/README.md#contributing-a-driver).

## Pull requests

1. Fork the repository and create a branch from `main`.
2. Add tests. Every new feature or behavior change needs an mdtest in
   `tests/mdtest/`; user-visible behavior also belongs in `docs/`.
   CLI changes need a `trycmd` case in `rust/crates/sqlty-cli/tests/cli/`, or an e2e
   test in `tests/e2e/` for `breaking`, `complete` and `server`, which still run in
   Python. A change to how an operator, aggregate or JSON accessor is typed is an
   inference rule: follow
   [`rust/crates/sqlty-sql/rules/README.md`](rust/crates/sqlty-sql/rules/README.md).
3. Commit the change to `spec/` first, on its own; a change with no spec impact carries a
   `Spec: none (<reason>)` trailer. CI checks the order.
4. Run `uv run prek run --all-files` and `uv run pytest`.
5. Keep the pull request focused on one change and describe what changed and why.
   Reference the issue it resolves (`Fixes #123`).
6. Fill in the pull request template, including the AI disclosure.

CI must pass and a maintainer must approve before merge.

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
- `warn` otherwise, including a rule that reports SQL SQLTy can't type: the user learns
  why a query is unchecked, and CI does not fail on SQLTy's gaps.

It ships off only for a reason its rule page gives in an "Off by default" line: it
conflicts with an existing rule or a documented workflow, it enforces a house style or
deployment choice each team makes, or it reports input SQLTy cannot see or would
misjudge. `redundant-optional` is off because it rejects the widened annotations of an
expand and contract migration; `redundant-literal` because one shared `Literal` alias
serves many queries; `prefer-text` is a house style; `unproven-join` would report every
join of an aggregating query in a schema that declares no keys.

The default set changes only in a major version. Before 1.0.0, any minor version may
change it, and the release notes list each change.

## Releases

Maintainers publish releases from GitHub Releases; the
[Release workflow](.github/workflows/pypi.yml) builds wheels and uploads them to
PyPI with trusted publishing. The version comes from `rust/Cargo.toml` (`[workspace.package]`).

To release:

1. Set the version everywhere it is written (`rust/Cargo.toml` and `Cargo.lock`, the plugin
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
   the release tag.
2. Run the Release workflow on `main` by hand (`workflow_dispatch`). Pull requests
   build the Linux x86_64 wheel only when packaging changes, and a nightly run every wheel; this run builds every wheel and the sdist, installs each wheel on every supported Python, and publishes
   to TestPyPI. Install from there and run `sqlty version`.
3. Publish a GitHub Release tagged `vX.Y.Z`. The workflow builds again and uploads to
   PyPI.

Supporting a new CPython means adding it to `requires-python` and the classifiers in
`pyproject.toml`, the test matrix in `.github/workflows/tests.yml`, and the wheel
build in `.github/workflows/pypi.yml`. Dropping one removes it from the same places.
See [Supported Python versions](docs/installation/index.md#supported-python-versions).

## License

Contributions are licensed under the [MIT License](LICENSE).
