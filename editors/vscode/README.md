# SQLTy for VS Code

Type-check the SQL in your Python code as you type: the diagnostics of `sqlty check`, each
on the span it is about, with a quick fix where `sqlty check --fix` has one and one that
ignores the rule on its line, completion
of table, column and function names in the query strings it checks, and SQL highlighting in strings
marked `--sql`. The `.sql` files of named queries that the
[`queries`](https://sqlty.kuncar.dev/guide/sql-files/) key names get their diagnostics too.

![VS Code: adding email to a --sql query, saving formats it and fixes its row type; making email nullable in schema.sql flags the query, and the quick fix adds | None; typing u. completes the columns of users](https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/vscode-demo.gif)

The extension runs `sqlty server` from your project, so the editor and CI agree. Add SQLTy
to the project's environment (`uv add --dev sqlty`); the extension bundles none.

On vscode.dev, github.dev and in Restricted Mode, there is no `sqlty server`, so the extension runs
the engine compiled to WebAssembly: diagnostics, quick fixes, completion, hover and signature help, without the
checks that read Python row types. The [documentation](https://sqlty.kuncar.dev/recipes/vscode/) covers the setup,
Restricted Mode, VS Code for the Web and other editors.

Languages: [Python](https://sqlty.kuncar.dev/installation/python/), [TypeScript and JavaScript](https://sqlty.kuncar.dev/installation/typescript/),
[Go](https://sqlty.kuncar.dev/installation/go/) (preview).

## Highlighting

A string marked `--sql` or `-- sql` is highlighted as SQL: keywords, function names, strings,
numbers, comments, operators and placeholders. The replacement fields of t-strings and
f-strings keep Python's colors, and in a triple-quoted string the marker may sit on the
first line that is not blank. The highlighting is a TextMate grammar, so it needs no
`sqlty server` and works on vscode.dev too.

```python
q = "--sql\nSELECT name FROM users WHERE id = %(id)s"  # SQL
query = t"--sql\nSELECT name FROM users WHERE id = {user_id}"  # SQL, {user_id} as Python
```

Highlighting in TypeScript, JavaScript, Rust and Go; checks in Python. The same marker colors
TypeScript and JavaScript template literals, and Rust and Go strings and raw strings.

In a `.sql` file that [`queries`](https://sqlty.kuncar.dev/guide/sql-files/) names, the server
(`sqlty` 0.9.1 or newer) colors tables, views, schemas, aliases, CTEs and columns by what they
resolve to in the schema. `sqlty.highlighting.enable` turns it off.

## Coming from another SQL highlighter

[python-string-sql](https://marketplace.visualstudio.com/items?itemName=ptweir.python-string-sql),
[Inline SQL](https://marketplace.visualstudio.com/items?itemName=qufiwefefwoyn.inline-sql-syntax),
[Python SQL](https://marketplace.visualstudio.com/items?itemName=AzharuddinSyed.python-sql) and
[SQL in Python Highlighter](https://marketplace.visualstudio.com/items?itemName=eluc1a.sql-in-python-highlighter)
mark SQL strings with the same `--sql` comment, so the strings you marked for them are already
highlighted and checked by SQLTy against your schema. Keep one highlighter enabled, so one grammar
colors each string.

## Settings

| Setting | Default | Meaning |
|---------|---------|---------|
| `sqlty.path` | `[]` | `sqlty` executables to try first |
| `sqlty.interpreter` | `[]` | The interpreter whose `sqlty` runs; empty is the one selected in the Python extension |
| `sqlty.breaking.against` | empty | A baseline for `sqlty breaking`: a git revision, a `--save` snapshot or schema files |
| `sqlty.breaking.direction` | `both` | `both`, `forward` or `backward`, as `sqlty breaking --direction` |
| `sqlty.completion.enable` | `true` | Complete table, column and function names in query strings; needs `sqlty` 0.4.0 or newer |
| `sqlty.highlighting.enable` | `true` | Color `.sql` query files by the schema; needs `sqlty` 0.9.1 or newer |
| `sqlty.trace.server` | `off` | Log the protocol messages in the output channel |

`sqlty` is looked up in `sqlty.path`, then in the interpreter's environment, then on `PATH`.
The extension needs `sqlty` 0.3.0 or newer: an older `sqlty` is skipped, and when every one found
is older, an error names each with its version. The output channel logs the version that runs.

## Breaking changes

With `sqlty.breaking.against` set to `main`, each check also runs `sqlty breaking --against main`:

- Forward, with every check: your buffer's queries against the schema of `main`. Source:
  `sqlty breaking (forward)`.
- Backward, when the project loads and when a schema or a configuration file is saved: the
  queries of `main` against your schema, in every file. Source: `sqlty breaking (backward)`.
  A finding in a file you have changed since sits on its first line and names its line in
  `main`.

## Fix and format on save

`source.fixAll.sqlty` is `sqlty check --fix`; `source.format.sqlty` is `sqlty format`, which
lays out the query strings and leaves the rest to your Python formatter.

```json
{
  "[python]": {
    "editor.codeActionsOnSave": {
      "source.fixAll.sqlty": "explicit",
      "source.format.sqlty": "explicit"
    }
  }
}
```

## Commands

Type `sqlty` in the Command Palette: fix, format, wrap (`sqlty rewrite`) or strip the
queries of a file, check the whole workspace, pick a baseline for breaking changes,
explain a rule, open the file in the [playground](https://sqlty.kuncar.dev/playground/),
restart the server, and show its logs or debug information. The
[docs](https://sqlty.kuncar.dev/recipes/vscode/#commands) list each.

## Development

```bash
npm ci
npm run check    # tsc, oxlint, oxfmt
npm test         # opens fixture/ in VS Code; needs a sqlty with `sqlty server` on PATH
```

`npm run demo` re-records `docs/assets/vscode-demo.gif` from `sqlty.vsix` in
[openvscode-server](https://github.com/gitpod-io/openvscode-server) at `$OPENVSCODE_SERVER`;
it needs `sqlty` on `PATH`, Playwright, ffmpeg and gifsicle.

`npm run package` writes `sqlty.vsix`. Each GitHub release publishes it under the
release's version, to the Visual Studio Marketplace and Open VSX, both by trusted publishing (no
token; the `vscode` environment); run the workflow by hand to publish the
version in `package.json` (`.github/workflows/vscode.yml`).
