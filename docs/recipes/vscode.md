---
description: How to use the SQLTy VS Code extension to see SQL diagnostics in Python as you type, with quick fixes, column completion and SQL highlighting.
---

# VS Code

The SQLTy extension shows what `sqlty check` reports while you type, each diagnostic
under the name, row type or query it is about, with the fix of `sqlty check --fix` as a
quick fix.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

```python
from sqlty import SQL

# error[45:49]: [unknown-column] "column `nmae` does not exist in `users`"
q = SQL[tuple[int, str]]("--sql\nSELECT id, nmae FROM users")
```

The editor underlines `nmae`, and hovering it shows the message and a link to the
rule's page.

## Install

Install **SQLTy** from the
[Visual Studio Marketplace](https://marketplace.visualstudio.com/items?itemName=jirikuncar.sqlty),
or from [Open VSX](https://open-vsx.org/extension/jirikuncar/sqlty) in Cursor, VSCodium and
other editors built on VS Code:

```bash
code --install-extension jirikuncar.sqlty
```

The extension runs `sqlty server` from your project's environment, so add SQLTy there:

```bash
uv add --dev sqlty
```

!!! info "The editor and CI run the same SQLTy"
    The extension bundles no SQLTy. It runs the version your project pins, with your
    `[tool.sqlty]` settings, so it reports what `sqlty check` reports in CI.

## How the server is found

The first `sqlty` of version 0.3.0 or newer runs:

| Order | Where | Set by |
|-------|-------|--------|
| 1 | Each path of `sqlty.path` | You |
| 2 | `python -m sqlty` of the interpreter | `sqlty.interpreter`, else the one selected in the Python extension |
| 3 | `sqlty` on `PATH` | Your shell |

!!! warning "An older SQLTy is skipped"
    The extension reads `sqlty --version` and skips a `sqlty` older than it supports,
    even one in `sqlty.path`: an older server would start and quietly miss the settings it
    predates, such as `sqlty.breaking.against`. When every `sqlty` found is older, the error
    names each one, its version and where it was found. Upgrade the project's:
    `uv add --dev 'sqlty>=0.3.0'`.

The extension restarts the server when one of these changes, or when you run
**SQLTy: Restart Server**. Saving `sqlty.toml`, `pyproject.toml`, `Cargo.toml` or a `.sql` file reloads the
project's settings and schema without a restart.

In a multi-root workspace each folder gets its own server, found with that folder's settings
and interpreter. A folder inside another one shares the outer folder's server, and a file
outside every folder is not checked.

## Fix on save

`source.fixAll.sqlty` is `sqlty check --fix` on the file: a stale `SQL[T]` is rewritten,
an inline `--sql` comment is split onto its own line, and so on. Run it on every save:

```json
{
  "[python]": {
    "editor.codeActionsOnSave": {
      "source.fixAll.sqlty": "explicit"
    }
  }
}
```

## Format on save

`source.format.sqlty` is `sqlty format` on the file: it lays out the query strings with
sqruff. It is a code action, not a document formatter, so Ruff or Black still formats the
Python code. Run both on every save:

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

Open the Command Palette (Ctrl+Shift+P, or Cmd+Shift+P on macOS) and type `sqlty`:

| Command | What it does |
|---------|--------------|
| **SQLTy: Fix All in File** | `sqlty check --fix` on the file, as `source.fixAll.sqlty` |
| **SQLTy: Format Queries in File** | `sqlty format` on the file, as `source.format.sqlty` |
| **SQLTy: Wrap Queries in SQL[T]** | `sqlty rewrite` on the file, as `source.rewrite.sqlty` |
| **SQLTy: Strip SQL[T] Wrappers** | `sqlty strip` on the file, as `source.strip.sqlty` |
| **SQLTy: Check Workspace** | `sqlty check` of each workspace folder, in the Problems panel |
| **SQLTy: Check Breaking Changes Against...** | Picks a branch, tag, snapshot or schema for `sqlty.breaking.against` |
| **SQLTy: Explain Rule...** | Opens the page of a rule; the rules under the cursor come first |
| **SQLTy: Open in Playground** | Opens the file, its schema and its settings in the [playground](../playground.md), and copies the link |
| **SQLTy: Restart Server** | Starts `sqlty server` again |
| **SQLTy: Show Logs** | Shows the **SQLTy** output channel |
| **SQLTy: Show Debug Information** | Logs which `sqlty` runs, from where and with which settings, and copies it for a bug report |

The server checks the files open in the editor. **Check Workspace** runs `sqlty check`
once for the rest; a file you open is the server's again.

!!! note "Wrap and strip need `sqlty` 0.6.0"
    An older `sqlty server` has no `source.rewrite.sqlty` or `source.strip.sqlty`
    action, and the command says so.

## Completion

Inside a query string, the editor completes table names after `FROM` and `JOIN`, and the
columns of the tables in scope after `alias.` and in `SELECT`, `WHERE`, `ON`,
`GROUP BY` and `ORDER BY`. Each column shows its table or alias, and its type and
nullability once selected. With nothing typed and several tables in scope, columns come
qualified, `o.user_id` and `u.id`, so the inserted name is never ambiguous. Before the
query has a `FROM`, a typed column name completes from every table that has it, each
naming its table, so a query can be written columns first; after `FROM`, the tables that
have the selected columns come first. A column of the tables in scope also matches when the
typed letters appear in it in order from the start of a word, `uid` for `user_id` and `usd`
for `used_at`, after those that start with them. Typing `.`
opens the list. After `JOIN`, the tables a foreign
key links to one in scope come first, with the `ON` clause that joins them:
`orders ON orders.user_id = u.id`. In `ORDER BY` and `GROUP BY`, the aliases and positions
of the select list come first, and hover on one shows the result column it names. Inside a
string compared with a column or written to it, such as `status = '`, the enum labels or
`CHECK` constants the column holds complete, and nothing else. A typed
word in an expression also completes to the functions the schema defines and the dialect's built-ins, after the columns, and inserts
`name(`. Last come the keywords and clause skeletons that fit the cursor: the statements in
an empty query, `DISTINCT` after `SELECT`, `ALL` and `SELECT … FROM …` after `UNION`, and
after a finished clause the clauses the dialect allows next, such as `WHERE`, `ORDER BY`,
`RETURNING` or `ON CONFLICT`. A skeleton is a snippet: Tab moves to its next blank.

A string completes exactly when `sqlty check` checks it, by the same rules:

```python
from sqlty import SQL

q = SQL[tuple[int, str]]("--sql\nSELECT id, <CURSOR> FROM users")
# completions: id column users
# completions: name column users
```

A string passed to a [query helper](../guide/helpers.md), with no marker:

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T]) -> list[T]: ...

fetch_all("SELECT u.<CURSOR> FROM users u", tuple[int, str])
# completions: id column u
# completions: name column u
```

A method whose receiver has an evident class, as in `check`:

```python
from typing import Annotated, LiteralString
from sqlty import SQL

class Db:
    def fetch_one[T](self, query: Annotated[LiteralString, SQL], form: type[T]) -> T: ...

db = Db()
db.fetch_one("SELECT name FROM users WHERE <CURSOR> = 1", str)
# completions: id column users
# completions: name column users
```

Adjacent literals are one query, so a table name completes in the last of them:

```python
q = (
    "--sql\n"
    "SELECT count(*) "
    "FROM us<CURSOR>"
)
# completions: users table public
```

A function registered in [`[[tool.sqlty.functions]]`](../guide/helpers.md#helpers-you-cannot-annotate)
completes too. What `check` does not check does not complete: a call to anything else,
an f-string, a variable.

```python
def run(query: str) -> None: ...

run("SELECT <CURSOR> FROM users")
# completions: None
```

!!! note "Other suggestions stay in the list"
    VS Code merges the suggestions of every extension. Inside a query string, SQLTy's
    come first, ranked by `sortText`, and the Python extension's word suggestions
    follow: a language server cannot remove the suggestions of another.

Turn it off with `"sqlty.completion.enable": false`; the server then does no completion
work. It needs `sqlty` 0.4.0 or newer, and with an older one the output channel says so.

## Hover

Hover a word of a query string to see what it is. A column shows its SQL type, whether
it can be NULL and where it comes from; a table or view lists its columns; a word at the
top level of a select item shows the result column, with the inference rule that typed
it, as `sqlty check --explain` does; a function name before `(` shows the overloads that
take as many arguments as the call passes, with a link to its documentation:

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, total INTEGER);
```

```python
q = "--sql\nSELECT user_id, SUM(total) AS spe<CURSOR>nt FROM orders GROUP BY user_id"
# hover: Result column `spent`: `int | None` (`BIGINT`)
# hover:
# hover: Typed by `postgres.aggregate.sum-integers`: Summing small integers widens to bigint so the sum fits.
# hover:
# hover: PostgreSQL 17 documentation, 9.21, Table 9.60 General-Purpose Aggregate Functions (sum ( smallint ) → bigint, sum ( integer ) → bigint)
```

VS Code shows the hovers of every extension together, so SQLTy's sits next to Pylance's.

## Signature help

Typing `(` or `,` in a call of a built-in function shows its overloads, with a link to the
database's documentation, and highlights the parameter the argument binds to. The active
overload is the first that takes as many arguments as the call has so far:

```python
q = "--sql\nSELECT left(name, <CURSOR>) FROM users"
# signature: > left(string: text, **n: integer**) -> text
```

PostgreSQL's, MySQL's and SQLite's catalogs come from their documentation and DuckDB's from `duckdb_functions()`; MySQL's and SQLite's name parameters without types.

## Go to definition

Go to Definition (F12) on a table, view or column of a query string opens the schema file
at the statement that last defined it: the `CREATE TABLE`, or the `ALTER TABLE` that added
or renamed the column. On an alias or a CTE it goes to where the query names it, and on a
column of a CTE or a subquery, or an `ORDER BY` or `GROUP BY` alias or position, to the
select item that gives it. With `sqlty server`, it works in the `.sql` files `queries` names
too.

## Highlighting

A string marked `--sql` or `-- sql` is highlighted as SQL: keywords, function names,
strings, numbers, comments, operators and placeholders. Other strings stay Python
strings, and so do raw strings and bytes:

```python
q = "--sql\nSELECT name FROM users WHERE id = %(id)s"  # SQL
plain = "SELECT name FROM users"  # a Python string
```

In a t-string or an f-string marked `--sql`, the replacement fields keep the colors of
Python, so you can tell the expressions from the query:

```python
user_id, column = 1, "name"
query = t"--sql\nSELECT name FROM users WHERE id = {user_id}"  # SQL, {user_id} as Python
legacy = f"--sql\nSELECT {column} FROM users"  # SQL, {column} as Python
```

!!! note "A highlighted f-string is still not checked"
    `sqlty check` checks t-strings (`SQLTemplate[T]`), but it skips f-strings and reports
    them as [`fstring-skipped`](../reference/rules/fstring-skipped.md).

In a triple-quoted string, the marker may also sit on the first line that is not blank:

```python
q = """
--sql
SELECT name FROM users
"""
```

Once the file is checked, every string `sqlty check` reads is colored, marker or not: the
argument of sqlty's `SQL[T](...)`, and the query of an annotated helper, a `[[tool.sqlty.functions]]`
function or a driver call such as `conn.execute(...)`. A string sqlty does not read keeps the colors of Python, even when it
starts with `SELECT`:

```python
import sqlite3

conn = sqlite3.connect("app.db")
conn.execute("SELECT name FROM users WHERE id = ?", (1,))  # SQL, once checked
plain = "SELECT name FROM users"  # a Python string
```

The colors are your theme's semantic token colors for each kind of name, as in a `.sql`
file, and follow `editor.semanticTokenColorCustomizations`. They are painted over the
string, so Pylance keeps coloring the rest of the file. Until the first check, and with a
server older than the extension, a TextMate grammar colors marked strings, with no server.
A query split across adjacent literals is colored by the grammar in its first literal only.

### TypeScript, JavaScript, Rust and Go

The same marker colors SQL in TypeScript and JavaScript template literals, Rust strings and
raw strings, and Go strings and raw strings. These languages get highlighting only, no
checks yet:

```rust
let row = sqlx::query(r#"--sql
    SELECT id, name FROM users WHERE id = $1
"#);
```

```go
rows, err := db.Query(`--sql
    SELECT id, name FROM users WHERE id = $1`, id)
```

The `${...}` expressions of a template literal keep the colors of TypeScript. A Rust raw
string is colored with up to three `#`.

In TypeScript and JavaScript, the server also completes and hovers the SQL of the tagged
templates that [`@sqlty/eslint-plugin`](eslint.md) checks, `` sql`...` `` by default: set
`sqlty.typescript.targets` to the plugin's `targets`, and put the schema in a `sqlty.toml`:
the extension starts in a folder that has one, so a TypeScript project without SQLTy never
looks for a server. ESLint reports their diagnostics, and the extension colors their SQL
like a Python query's. The bundled engine of Restricted Mode and VS Code for the Web reads
Python only.

!!! note "Semantic tokens override the grammar"
    A language server that colors strings paints over the SQL. The extension sets
    `"rust-analyzer.semanticHighlighting.strings.enable"` to `false` by default, the setting
    rust-analyzer offers so that grammars color string contents; set it to `true` to give
    rust-analyzer the strings back. gopls sends no semantic tokens unless `ui.semanticTokens`
    is on.

In a `.sql` file that [`queries`](../guide/sql-files.md) names, the server (`sqlty` 0.9.1 or
newer) colors names by what they resolve to in the schema: tables, views, schemas, aliases,
CTEs and columns; `sqlty.highlighting.enable` turns this and the coloring of strings off.

!!! tip "Strings marked for another highlighter"
    [python-string-sql](https://marketplace.visualstudio.com/items?itemName=ptweir.python-string-sql),
    [Inline SQL](https://marketplace.visualstudio.com/items?itemName=qufiwefefwoyn.inline-sql-syntax)
    and other SQL highlighters for Python mark strings with the same `--sql` comment, so SQLTy
    highlights and checks them as they are. Keep one highlighter enabled, so one grammar colors
    each string.

## Breaking changes

Set `sqlty.breaking.against` to a baseline, and the editor also shows what
[`sqlty breaking`](../guide/breaking-changes.md) reports against it:

```json
{
  "sqlty.breaking.against": "main"
}
```

| Direction | What is checked | When |
|-----------|-----------------|------|
| `forward` | Your queries against the schema of the baseline | With every check of a file |
| `backward` | The queries of the baseline against your schema | When the project loads, and when you save a schema or a configuration file |

`sqlty.breaking.direction` picks one; the default is `both`. A finding's source is
`sqlty breaking (forward)` or `sqlty breaking (backward)`, and it has no quick fix: the
fix belongs to the migration or the code, depending on which ships first.

!!! note "A moved baseline is read again on reload"
    The server resolves `main` when the project loads. When `main` moves, save a schema
    or run **SQLTy: Restart Server**.

## Settings

| Setting | Default | Meaning |
|---------|---------|---------|
| `sqlty.path` | `[]` | `sqlty` executables to try first |
| `sqlty.interpreter` | `[]` | The interpreter whose `sqlty` runs; empty is the one selected in the Python extension |
| `sqlty.breaking.against` | empty | A baseline for `sqlty breaking`: a git revision, a `--save` snapshot or schema files |
| `sqlty.breaking.direction` | `both` | `both`, `forward` or `backward` |
| `sqlty.completion.enable` | `true` | Complete table, column and function names in query strings |
| `sqlty.typescript.targets` | `[{"tag": "sql"}]` | The tagged templates of TypeScript and JavaScript files to complete and hover SQL in, as the `targets` of `@sqlty/eslint-plugin` |
| `sqlty.trace.server` | `off` | Log the protocol messages in the **SQLTy** output channel |

## Restricted Mode

In Restricted Mode, the extension runs the engine it bundles, compiled to WebAssembly, as on
[VS Code for the Web](#vs-code-for-the-web): diagnostics with their quick fixes, completion,
hover, signature help, go to definition and SQL highlighting in the query strings, with what the
web leaves out. When you trust the folder,
`sqlty server` takes over, without a reload.

!!! warning "The server waits for trust"
    The server comes from the folder's own environment: `sqlty.path`, the selected
    interpreter or `PATH`. A folder you have not trusted would choose what runs. The bundled
    engine runs no process and no code of the folder: it only reads its configuration and
    schema files.

## VS Code for the Web

On [vscode.dev](https://vscode.dev) and [github.dev](https://github.dev), the browser runs
no processes, so there is no `sqlty server`. The extension runs the engine itself, compiled
to WebAssembly, as the [playground](../playground.md) does: diagnostics with their quick
fixes, completion, hover, signature help and go to definition in the query strings, and SQL
highlighting. Both answer as `sqlty server` does, from the same code.

[Open the examples on github.dev](https://github.dev/jirikuncar/sqlty/blob/main/examples/07_joins/queries.py)
to try it: install the recommended **SQLTy** extension when VS Code offers it, then open a
`queries.py` of another example. Each example has its own `pyproject.toml`, so each is
checked against its own schema.

!!! note "Needs `sqlty` 0.6.0"
    vscode.dev and github.dev install the extension from the Marketplace. The engine
    ships with `sqlty` 0.6.0; earlier releases of the web extension highlight only.

The configuration is found as `sqlty check` finds it: the closest `sqlty.toml`,
`pyproject.toml` with `[tool.sqlty]` or `Cargo.toml` with a SQLTy table above each file,
with `extend` applied, so each project of a monorepo gets its own. The engine reads
`dialect`, `schema`, `rules`, `types`, `import-style` and `param-types`.

!!! note "What the web leaves out"
    The checks that read row types from Python source (`column-type-mismatch` of a
    `TypedDict`, ...), the parameters of driver calls (`param-count-mismatch`), helpers
    registered in `functions`, named `databases`, `overrides`, `queries` files, the
    commands that run `sqlty` (Check Workspace and Check Breaking Changes Against) and
    breaking changes need `sqlty server`, on the desktop.

## Other editors

`sqlty server` runs in any LSP client: see [Neovim, Vim, Helix and Emacs](editors.md) for their
setup, the server's options and SQL highlighting.
