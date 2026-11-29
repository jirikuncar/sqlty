---
description: How to install sqlty with uv, pip or Homebrew, which Python versions and platforms have wheels, how to add the coding agent skills and verify the install.
---

# Installation

To try sqlty first, the [playground](playground.md) runs it in your browser.

## Requirements

- Python 3.14 or 3.15 for the `sqlty` package, see
  [Supported Python versions](#supported-python-versions). The
  [native executable](#the-sqlty-command-alone) needs no Python and runs
  `sqlty check` on code for any Python 3 version.
- A [Rust toolchain](https://rustup.rs/) 1.99 or newer, only when no wheel
  matches your platform, or when installing from a git checkout

## Install

### pip

```bash
pip install sqlty
```

### uv

```bash
uv add sqlty
```

### poetry

```bash
poetry add sqlty
```

### From source

```bash
git clone https://github.com/jirikuncar/sqlty.git
cd sqlty
uv sync --all-groups
```

### The `sqlty` command alone

Your code imports `sqlty`, so it belongs in your project's dependencies. To run the
command without adding it, or outside Python:

```bash
uvx sqlty check                     # the Python package, in a throwaway environment
brew install jirikuncar/sqlty/sqlty # the native executable, from Homebrew
npx @sqlty/cli check                # the native executable, from npm
```

The native executable reads your project as the Python package does. It takes the
environment of the project from `VIRTUAL_ENV`, an active Conda environment, or the
nearest `.venv`, and runs `complete` and `breaking` with the `sqlty` package of
that environment. Its `sqlty server` takes no breaking baseline yet. It is built
for Linux (static, x86_64 and aarch64), macOS and Windows.

### Optional dependencies

- `sqlty[psycopg]` installs psycopg 3 for the
  [psycopg helpers](guide/psycopg.md).
- `sqlty[rustmy]` installs rustmy for the [rustmy helpers](guide/rustmy.md).

### Rust extension

sqlty's engine is a compiled Rust extension. Wheels are published for Linux
(x86_64 and aarch64, glibc and musl), macOS (Intel and Apple silicon) and
Windows (x64 and arm64). Elsewhere pip builds from the sdist, and a git
checkout builds from source; both need a [Rust toolchain](https://rustup.rs/). See
[Engine](reference/engine.md).

## Supported Python versions

sqlty supports the two latest CPython releases: 3.14 and 3.15. CI tests both, as
well as the free-threaded 3.14t and 3.15t. Every release ships wheels for 3.14
and, on Linux, 3.14t, plus one stable ABI (`abi3t`) wheel per platform that installs
on 3.15, 3.15t and later.

| Python | Status |
|--------|--------|
| 3.15 | Supported |
| 3.14 | Supported |
| 3.13 and older | Not supported |

These are the versions the `sqlty` package installs on, which code with `SQL[T]`
imports. The [native executable](#the-sqlty-command-alone) runs `sqlty check` on code
for any Python 3 version.

When a new CPython is released, sqlty adds it and drops the oldest supported one.
The reason is maintenance cost. sqlty's checks follow Python's typing features,
and its 3.14 wheels are built per interpreter.

An older Python stays supported only while a maintainer takes ownership of it:
testing it, fixing what breaks on it, and answering its issues. To volunteer, open
an issue.

!!! warning "Dropping a Python version can be a major release"
    If keeping an older Python would cause compatibility problems or a burden on
    the maintainers, a new major version can drop it at any time, without waiting
    for the next CPython release. `requires-python` keeps installers on the last
    release that supports your interpreter.

## Coding agents

sqlty ships Agent Skills for Claude Code, Codex, Cursor, VS Code and other
agents. In Claude Code:

```text
/plugin marketplace add jirikuncar/sqlty
/plugin install sqlty@sqlty
```

[Coding agents](recipes/agents.md) covers every agent, and `sqlty skill --install`.

## Verify

```bash
sqlty version
sqlty --help
```

## Next steps

- [Quickstart](quickstart.md)
- [Use cases](use-cases.md)
- Contributing: [DEVELOPMENT.md](https://github.com/jirikuncar/sqlty/blob/main/DEVELOPMENT.md)
  covers the development setup and tests.
