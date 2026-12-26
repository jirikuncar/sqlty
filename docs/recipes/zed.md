---
description: How to use the SQLTy Zed extension to see SQL diagnostics in Python as you type, with quick fixes, completion, hover and SQL highlighting.
---

# Zed

The SQLTy extension runs `sqlty server` in Zed: what `sqlty check` reports, as you type,
with the fix of `sqlty check --fix` and `# sqlty: ignore[rule]` as quick fixes, completion of
table, column and function names, hover, signature help, go to definition and SQL highlighting in the
strings `sqlty check` checks. It runs next to Zed's Python servers.

![Zed: adding email to a --sql query flags its row type and the quick fix adds str; making email nullable in schema.sql flags the query again and the fix adds | None; typing u. completes the columns of users](../assets/zed-demo.gif)

## Install

Until it is listed in Zed's extension registry, install it as a dev extension: clone
[jirikuncar/sqlty](https://github.com/jirikuncar/sqlty), run **zed: install dev extension**
from the command palette and pick the `editors/zed` directory. Zed builds it with Rust installed by
[`rustup`](https://www.rust-lang.org/tools/install).

## How the server is found

| Order | Where |
|-------|-------|
| 1 | `lsp.sqlty.binary.path` in the settings; a relative path is read from the project root |
| 2 | `sqlty` on the project's `PATH` |
| 3 | The newest `@sqlty/cli` executable from npm, downloaded once into the extension's directory |

A uv project keeps SQLTy in `.venv/bin`, which is on `PATH` only when Zed starts from the
activated environment. To run the version the project pins, so the editor reports what CI
reports:

```json
{
  "lsp": {
    "sqlty": {
      "binary": { "path": ".venv/bin/sqlty" }
    }
  }
}
```

## Settings

`lsp.sqlty.initialization_options` takes the options of the
[language server](editors.md#settings):

```json
{
  "lsp": {
    "sqlty": {
      "initialization_options": { "breaking": { "against": "main" } }
    }
  }
}
```

## `.sql` files

Zed reads `.sql` files with the [SQL extension](https://zed.dev/extensions/sql). Install it,
and SQLTy checks the files of named queries that the [`queries`](../guide/sql-files.md) key
names.

## TypeScript and JavaScript

The server completes, hovers and highlights the SQL of the templates that
[`@sqlty/eslint-plugin`](eslint.md) checks, and leaves the diagnostics to ESLint. It starts
in these files only when you name it:

```json
{
  "languages": {
    "TypeScript": { "language_servers": ["sqlty", "..."] },
    "TSX": { "language_servers": ["sqlty", "..."] },
    "JavaScript": { "language_servers": ["sqlty", "..."] }
  }
}
```

## Highlighting

Zed colors the SQL of checked strings from the server's semantic tokens, which it asks for
only when `semantic_tokens` is on:

```json
{
  "languages": {
    "Python": { "semantic_tokens": "combined" }
  }
}
```

`combined` keeps Zed's tree-sitter colors for the Python code and adds the server's for the
SQL.
