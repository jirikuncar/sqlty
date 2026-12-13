---
title: Install SQLTy with uv, pip, npx or Homebrew
description: Install SQLTy with uv, pip, npx, Homebrew, VS Code or GitHub Actions, for Python, TypeScript and Go, and verify the install.
---

# Installation

SQLTy checks raw SQL in Python, TypeScript and Go. Pick your language for a guide from
install to the first check in CI:

- [Python](python.md): the `sqlty` package and command
- [TypeScript and JavaScript](typescript.md): the ESLint plugin
- [Go](go.md): `sqlty.SQL`, `pgxq` and `sqlty-vet` for `go vet`

To try it first, the [playground](../playground.md) runs SQLTy in your browser.

## Every channel

| Channel | Command | Installs |
|---------|---------|----------|
| uv | `uv add sqlty` | Python package: `SQL[T]`, the `sqlty` command and the language server |
| pip | `pip install sqlty` | Python package |
| Poetry | `poetry add sqlty` | Python package |
| `uvx` | `uvx sqlty check` | Python package, in a throwaway environment |
| npm | `npx @sqlty/cli check` | Native executable, no Python |
| Homebrew | `brew install jirikuncar/sqlty/sqlty` | Native executable, no Python |
| VS Code | `code --install-extension jirikuncar.sqlty` | Editor extension, from the [Marketplace](https://marketplace.visualstudio.com/items?itemName=jirikuncar.sqlty) or [Open VSX](https://open-vsx.org/extension/jirikuncar/sqlty) |
| pre-commit | `repo: https://github.com/jirikuncar/sqlty` | Hooks `sqlty-rewrite` and `sqlty-check`, see [CI and pre-commit](../recipes/ci.md#pre-commit) |
| GitHub Actions | `uv run sqlty check --output-format github .` | Annotations on the diff, see [GitHub Actions](../recipes/ci.md#github-actions) |
| ESLint | `npm install --save-dev @sqlty/eslint-plugin` | ESLint plugin for `sql` templates, see [TypeScript and JavaScript](typescript.md) |
| Go | `go get github.com/jirikuncar/sqlty/go` | `sqlty.SQL` and `pgxq`; `sqlty-vet` checks them, see [Go](go.md) |
| JavaScript | `npm install @sqlty/wasm` | The engine as WebAssembly, see [Embedding in JavaScript](../recipes/embedding.md) |
| Claude Code | `/plugin marketplace add jirikuncar/sqlty`, then `/plugin install sqlty@sqlty` | Agent Skills, see [Coding agents](../recipes/agents.md) |

## Python package or native executable

Both run the same Rust engine and read the same configuration.

- The **Python package** belongs in your project's dependencies when your code imports
  `sqlty`, for `SQL[T]` and the [psycopg](../guide/psycopg.md) and
  [rustmy](../guide/rustmy.md) helpers. It needs Python 3.12 to 3.15.
- The **native executable** needs no Python. It checks code written for Python 3.12 to
  3.15, so it fits CI images, pre-commit and editors outside the project's
  environment. Builds are static for Linux (x86_64 and aarch64), and native for macOS and
  Windows. Outside a virtual environment it finds the project's from `VIRTUAL_ENV`, an
  active Conda environment or the nearest `.venv`.

Code that imports `sqlty` needs the package anyway, so the native executable is for
running the command, not for the annotations.

## Requirements

- Python 3.12 to 3.15 for the `sqlty` package, see
  [Supported Python versions](#supported-python-versions).
- A [Rust toolchain](https://rustup.rs/) 1.99 or newer, only when no wheel matches your platform, or to
  build from a git checkout.

### Optional dependencies

- `sqlty[psycopg]` installs psycopg 3 for the [psycopg helpers](../guide/psycopg.md).
- `sqlty[rustmy]` installs rustmy for the [rustmy helpers](../guide/rustmy.md).

### Wheels

Wheels are published for Linux (x86_64 and aarch64, glibc and musl), macOS (Intel and
Apple silicon) and Windows (x64 and arm64). Elsewhere pip builds from the sdist, which
needs a Rust toolchain. See [Engine](../reference/engine.md).

### From source

```bash
git clone https://github.com/jirikuncar/sqlty.git
cd sqlty
uv sync --all-groups
```

## Supported Python versions

SQLTy supports CPython 3.12 to 3.15, for the package and for the code it checks
([`python-version`](../reference/configuration.md#python-version)). CI tests each of them,
as well as the free-threaded 3.14t and 3.15t. Every release ships wheels for 3.12, 3.13
and 3.14 and, on Linux, 3.14t, plus one stable ABI (`abi3t`) wheel per platform that
installs on 3.15, 3.15t and later.

| Python | Status |
|--------|--------|
| 3.15 | Supported |
| 3.14 | Supported, t-strings and `SQLTemplate` from here |
| 3.13 | Supported |
| 3.12 | Supported, the oldest |
| 3.11 and older | Not supported |

Why 3.12: the typing SQLTy reads and documents is written in it, with type parameter
lists and `type` statements for query helpers and row aliases (PEP 695) and f-strings that
nest quotes (PEP 701). 3.10 reached end of life in October 2026 and 3.11 gets security
fixes only ([status of Python versions](https://devguide.python.org/versions/)). What only
a newer Python offers, such as t-strings, works from that version on.

The native executable checks code for the same versions without needing Python itself.

!!! warning "Dropping a Python version can be a major release"
    If keeping an older Python would cause compatibility problems or a burden on the
    maintainers, a new major version can drop it at any time, without waiting for the
    next CPython release. `requires-python` keeps installers on the last release that
    supports your interpreter.

## Verify

```bash
sqlty version
sqlty --help
```

## Shell completion

`sqlty generate-shell-completion SHELL` prints a script that completes commands and
options, and in bash, zsh, fish and Nushell rule names and dialects too. Homebrew installs the bash, zsh and fish scripts for you. Otherwise
add the line for your shell to its startup file:

| Shell | Startup file | Line |
|-------|--------------|------|
| bash | `~/.bashrc` | `eval "$(sqlty generate-shell-completion bash)"` |
| zsh | `~/.zshrc` | `eval "$(sqlty generate-shell-completion zsh)"` |
| fish | `~/.config/fish/config.fish` | `sqlty generate-shell-completion fish \| source` |
| Elvish | `~/.config/elvish/rc.elv` | `eval (sqlty generate-shell-completion elvish \| slurp)` |
| PowerShell | `$PROFILE` | `sqlty generate-shell-completion powershell \| Out-String \| Invoke-Expression` |

Nushell runs no command at startup, so save the script once and load it from
`config.nu`:

```nu
sqlty generate-shell-completion nushell | save -f ~/.config/nushell/sqlty.nu
```

Then add `use ~/.config/nushell/sqlty.nu *` to `config.nu`.

## Common questions

### Do I need a database to install or run SQLTy?

No. SQLTy reads column types from your `CREATE TABLE` statements, migrations or casts in
the query, so it installs and runs offline, in an editor, pre-commit or CI.

### Should I use `uvx`, `npx` or Homebrew?

Use `uv add sqlty` when your code imports `sqlty`. To run the command alone, use
`uvx sqlty` if you have uv, and `npx @sqlty/cli` or Homebrew where Python 3.14 isn't at
hand, such as a CI image or a project on an older Python.

### Why does `pip install sqlty` fail on Python 3.11?

The `sqlty` package needs Python 3.12 or newer, see
[Supported Python versions](#supported-python-versions). On an older Python, the native
executable, `npx @sqlty/cli check` or `brew install jirikuncar/sqlty/sqlty`, still checks
the code, read as Python 3.12.

### Why is the npm package `@sqlty/cli` and not `sqlty`?

npm refuses the unscoped name as too close to `sqlite`. `@sqlty/cli` installs the same
`sqlty` command, and pulls only the build for your platform.

### Does the VS Code extension include SQLTy?

No. It runs the `sqlty` of your project's environment, or the one on `PATH`, so the
editor reports what `sqlty check` reports in CI. See [VS Code](../recipes/vscode.md).

### How do I upgrade?

`uv lock --upgrade-package sqlty`, `pip install -U sqlty`, `brew upgrade sqlty`, or
`npx @sqlty/cli@latest`. `pre-commit autoupdate` moves the hooks to the latest release.

## Next steps

- [Quickstart](../quickstart.md)
- [Use cases](../use-cases.md)
- Contributing: [DEVELOPMENT.md](https://github.com/jirikuncar/sqlty/blob/main/DEVELOPMENT.md)
  covers the development setup and tests.
