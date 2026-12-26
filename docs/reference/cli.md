---
title: "SQLTy CLI reference"
description: "Reference for the SQLTy command line: rewrite, strip, format, check, complete, breaking, rule, skill, server and version, with flags and exit codes."
---

# CLI

<!-- generated:cli-usage -->
```text
sqlty [COMMAND]
```
<!-- /generated:cli-usage -->

<!-- generated:cli-options -->
| Option | Description |
|--------|-------------|
| `--version` | Print version and exit |
| `-h, --help` | Print help |
<!-- /generated:cli-options -->

```bash
sqlty rewrite .   # "--sql\n..." -> SQL[T]("--sql\n...")
sqlty check .     # lint row types, drift, SELECT *
sqlty check --fix .  # apply the fixable rules, report the rest
sqlty strip .     # SQL[T]("--sql\n...") -> "--sql\n..."
```

Each command takes files or directories (default: the current directory) and
processes every `.py` file under them, skipping the default and configured
[excludes](configuration.md#exclude-and-extend-exclude) (`.venv`, `.git`,
`node_modules`, ...) while walking a directory; a file named on the command
line is always processed unless `--force-exclude` is given. `check` of a named
file also reads the project modules it imports, so a helper, row type or fragment
defined elsewhere is checked as `sqlty check .` checks it; only the named files are
reported, and `redundant-optional`, which needs every query, is not. Imports are looked
for, as mypy and ty look for them, under the project's directory, those of the projects
holding it, their `src`, and the importer's package root: a module of a folder without
`__init__.py` elsewhere, which a full run also names by its bare name, is not
found. A path that does
not exist is an error. Each file uses `[tool.sqlty]` from the
nearest `pyproject.toml` above it that has one; see
[Configuration](configuration.md). Command-line flags override it.

`--project DIR` lets a monorepo task runner check one package without `cd`:
`sqlty check --project packages/api` checks that directory when no path is
named. The `sqlty` executable installed outside a Python environment (npm,
Homebrew) looks for the project's `.venv` from it. Paths named on the command
line, `--config-file`, `-c`, the excludes and the paths SQLTy prints stay
relative to the current directory.

## Configuration flags

To run SQLTy on a project without editing its `pyproject.toml`, pass the
settings on the command line or in a file of your own. The flags follow
[ty](https://docs.astral.sh/ty/reference/cli/) and
[ruff](https://docs.astral.sh/ruff/configuration/):

```bash
sqlty check --config-file ~/sqlty.toml .            # one file for every path
sqlty check -c 'schema = "db/"' -c 'dialect = "mysql"' .  # override single keys
sqlty check --isolated --schema db/ .               # defaults plus flags only
sqlty check --ignore select-star --error stale-type .  # rule severities
sqlty check --extend-exclude 'legacy/*' .           # skip more than the config does
sqlty rewrite --exclude migrations --exclude build .  # replace the excludes
```

`--config-file PATH` reads `[tool.sqlty]` from a file named `pyproject.toml` and
the same keys at the top level of any other file, such as `sqlty.toml`.

`sqlty.toml`:

```toml
schema = "db/schema"
extend-exclude = ["migrations"]

[rules]
select-star = "ignore"
```

It replaces the per-file lookup for every path, and its relative paths
(`schema`, `exclude`, `extend-exclude`) start from the current directory, so
the file can live outside the project. `SQLTY_CONFIG_FILE` sets it when
`--config-file` is not given. `--isolated` ignores every configuration file,
including `SQLTY_CONFIG_FILE`; it cannot be combined with `--config-file`.

`-c`/`--config KEY=VALUE` is a TOML assignment applied on top of whichever
configuration applies, `--isolated` included. Repeat it for several keys;
the last value of a key wins, and tables merge key by key, so
`-c 'rules.select-star = "ignore"'` keeps the other configured rules. Its
`schema`, `exclude` and `extend-exclude` are relative to the current directory,
like the flags of the same name, which take precedence.

`--error RULE`, `--warn RULE` and `--ignore RULE` set a rule's severity over
`[tool.sqlty.rules]` and `-c`; for a rule given several times, the last flag wins.

`--exclude GLOB` replaces `exclude` from the config together with the
default excludes; the config's `extend-exclude` still applies.
`--extend-exclude GLOB` adds to whichever list applies. Both repeat, and
their globs follow the rules of [`exclude`](configuration.md#exclude-and-extend-exclude),
relative to the current directory. `--force-exclude` applies the excludes to
files and directories named on the command line too, which is useful when a
tool such as pre-commit passes file names.

## Exit codes

| Code | Meaning |
|------|---------|
| 0 | Nothing to report: no `error` diagnostic from `check`, no file changed by `--check` or `--diff`, or the files were rewritten or stripped |
| 1 | `check` found an `error`-severity diagnostic, `breaking` found an `error`-severity breaking change, or `rewrite` / `strip` with `--check` or `--diff` found files that would change |
| 2 | Usage or configuration error (unknown option, unknown key or rule in `[tool.sqlty]`, a path that does not exist), a Python file that is not UTF-8 (reported and skipped; the other files are still processed), or an internal error |
| 130 | `check --watch` stopped by Ctrl+C |

## Common options

<!-- generated:cli-common-commands -->
`rewrite`, `strip`, `format`, `check` and `complete` accept:
<!-- /generated:cli-common-commands -->

<!-- generated:cli-options-common -->
| Option | Description |
|--------|-------------|
| `PATHS ...` | Files or directories (default: .); each file uses its nearest sqlty.toml, pyproject.toml or Cargo.toml. A project's config or schema file stands for the whole project |
| `--project DIR` | Check DIR when no path is named; the `sqlty` executable outside a Python environment looks for the project's .venv from DIR. Paths on the command line, --config-file, -c and the excludes stay relative to the current directory, and so do the paths SQLTy prints |
| `--dialect DIALECT` | SQL dialect: postgres, mysql, sqlite, mariadb, cockroachdb, or another sqlparser dialect such as duckdb. Default: [tool.sqlty] dialect, else postgres |
| `--schema SCHEMA` | Schema .sql file, directory or glob for every path; repeat for several. Default: [tool.sqlty] schema per project |
| `--migrations MIGRATIONS` | Migration .sql file, directory or glob for every path, in the order they run; repeat for several. They give the types when no schema is set. Default: [tool.sqlty] migrations per project |
| `--python PATH` | The Python environment imported helpers, row types and the Python version are read from: an interpreter (.venv/bin/python3), a virtual environment (.venv) or a sys.prefix directory (/usr). Default: [tool.sqlty] python, relative to its file, else VIRTUAL_ENV, a Conda environment, the nearest .venv, then python3 from PATH; the wheel uses the interpreter it runs in. Relative to the current directory |
| `--python-version {3.12,3.13,3.14,3.15}` | The Python version the sources are read as: which standard-library modules exist, and closed TypedDicts from 3.15. Default: [tool.sqlty] python-version, else the lower bound of requires-python, else the Python environment's |
| `--config-file PATH` | Use this file for every path instead of the nearest config file. Env: SQLTY_CONFIG_FILE. The file is [tool.sqlty] of a pyproject.toml, [package.metadata.sqlty] or [workspace.metadata.sqlty] of a Cargo.toml, or top-level keys of another file such as sqlty.toml; its relative paths are relative to the current directory |
| `--isolated` | Ignore every configuration file; use the defaults and command-line flags |
| `-c, --config KEY=VALUE` | Override a configuration key with a TOML assignment; repeat for several. For example `-c 'dialect = "mysql"'` or `-c 'rules.select-star = "ignore"'`. Paths are relative to the current directory |
| `--error RULE` | Treat RULE as severity error; repeat for several, the last flag for a rule wins |
| `--warn RULE` | Treat RULE as severity warn; repeat for several, the last flag for a rule wins |
| `--ignore RULE` | Treat RULE as severity ignore; repeat for several, the last flag for a rule wins |
| `--exclude GLOB` | Skip this glob while walking directories, replacing the other excludes. It replaces [tool.sqlty] exclude and the default excludes; repeat for several. Relative to the current directory |
| `--extend-exclude GLOB` | Skip this glob in addition to the other excludes. Repeat for several. Relative to the current directory |
| `--force-exclude` | Apply the excludes to files and directories named on the command line too |
| `--respect-gitignore` | Skip the files .gitignore ignores while walking directories. Default: [tool.sqlty] respect-gitignore, else true |
| `--no-respect-gitignore` | Walk the files .gitignore ignores too |
| `-v, --verbose` | Print each file that rewrite, strip or check --fix changes. With check, also the types of each named query of a query file |
| `-q, --quiet` | Suppress non-error output |
| `-h, --help` | Print help (see a summary with '-h') |
<!-- /generated:cli-options-common -->

`strip` accepts `--dialect` and `--schema` but does not use them.

SQLTy reads Python files as UTF-8. A file it changes keeps its byte order mark
and its line endings, `\n` or `\r\n`, as the first line has them.

## `sqlty rewrite`

Wrap `--sql` strings in `SQL[T](...)` with the inferred row type and add the
imports the types need. Implicitly concatenated strings are wrapped as one
query. Existing wrappers are left alone. `--sql` strings that are not plain
literals (f-, t-, raw or bytes strings, alone or in a concatenation) are
skipped and reported on stderr (`fstring-skipped`, `tstring-skipped`,
`unchecked-query`) unless `-q` is given or the rule is set to `ignore`; they
never change the exit code.

<!-- generated:cli-usage-rewrite -->
```text
sqlty rewrite [OPTIONS] [PATHS]...
```
<!-- /generated:cli-usage-rewrite -->

<!-- generated:cli-options-rewrite -->
| Option | Description |
|--------|-------------|
| `--check` | Do not modify files; print what would change and exit 1 if any file would |
| `--diff` | Print a unified diff instead of modifying files; exit 1 if any file would change |
| `--untyped {skip,sentinel}` | Row-returning queries of unknown row type: leave unwrapped (skip, default) or wrap as `SQL[UNTYPED](...)` (sentinel). Config: untyped in [tool.sqlty] |
<!-- /generated:cli-options-rewrite -->

Exit code: see [Exit codes](#exit-codes); 1 with `--check` or `--diff` when files would change.

## `sqlty strip`

Remove `SQL[...](...)` wrappers around `--sql` strings, including
hand-written row types such as `SQL[User]`, and the `sqlty` import line. When the
strings can't stand alone (a comment outside them, or line breaks that only the
call's parentheses allow), the parentheses stay: `SQL[T]("..."  # c\n)` becomes
`("..."  # c\n)`. A wrapper whose argument is not only string literals
(`SQL[T]("--sql..." + x)`) is left in place, as is a dotted `mod.SQL[T](...)`,
which `check` still checks.

<!-- generated:cli-usage-strip -->
```text
sqlty strip [OPTIONS] [PATHS]...
```
<!-- /generated:cli-usage-strip -->

<!-- generated:cli-options-strip -->
| Option | Description |
|--------|-------------|
| `--check` | Do not modify files; print what would change and exit 1 if any file would |
| `--diff` | Print a unified diff instead of modifying files; exit 1 if any file would change |
<!-- /generated:cli-options-strip -->

Exit code: see [Exit codes](#exit-codes); 1 with `--check` or `--diff` when files would change.

## `sqlty format`

Lay out each `--sql` query string with [sqruff](https://github.com/quarylabs/sqruff),
as one plain triple-quoted literal per query. See [Formatting](../guide/formatting.md).

<!-- generated:cli-usage-format -->
```text
sqlty format [OPTIONS] [PATHS]...
```
<!-- /generated:cli-usage-format -->

<!-- generated:cli-options-format -->
| Option | Description |
|--------|-------------|
| `--check` | Do not modify files; print what would change and exit 1 if any file would |
| `--diff` | Print a unified diff instead of modifying files; exit 1 if any file would change |
<!-- /generated:cli-options-format -->

Exit code: see [Exit codes](#exit-codes); 1 with `--check` or `--diff` when files would change.

## `sqlty check`

Lint `--sql` strings and `SQL[T](...)` wrappers. Prints one line per
diagnostic and a summary:

```text
queries.py:2: [narrow-type] SQL[tuple[int, str]] should be SQL[tuple[int, str, str]]
Found 1 error(s)
```

`--output-format full` adds the source lines under each diagnostic, with what it
reports underlined, its related locations and its fix:

```text
queries.py:2: [narrow-type] SQL[tuple[int, str]] should be SQL[tuple[int, str, str]]
 --> queries.py:2:9
  |
2 | q = SQL[tuple[int, str]]("--sql\nSELECT id, name, email FROM users")
  |         ^^^^^^^^^^^^^^^
  = fix:
2 - q = SQL[tuple[int, str]]("--sql\nSELECT id, name, email FROM users")
2 + q = SQL[tuple[int, str, str]]("--sql\nSELECT id, name, email FROM users")

Found 1 error(s)
```

<!-- generated:cli-usage-check -->
```text
sqlty check [OPTIONS] [PATHS]...
```
<!-- /generated:cli-usage-check -->

<!-- generated:cli-options-check -->
| Option | Description |
|--------|-------------|
| `--fix` | Apply the fixable rules (see `sqlty rule`), write the files, then report what remains |
| `--add-ignore` | Add a sqlty: ignore[rule] comment for every diagnostic, then report what remains. A comment goes on the line each diagnostic is reported on, merged into its sqlty: ignore[...] comment; a line inside a multi-line string or ended by a backslash takes none and stays reported |
| `--baseline PATH` | Report only the diagnostics this baseline file does not hold. Relative to the current directory. Default: [tool.sqlty] baseline |
| `--update-baseline` | Write every diagnostic to the baseline file, replacing it, then check against it |
| `--exit-zero` | Exit 0 even when an error-severity diagnostic is reported |
| `--exit-zero-on-warning` | Exit 0 when no diagnostic has severity error (the default). Cannot be combined with --error-on-warning |
| `--error-on-warning` | Exit 1 when any diagnostic has severity warn. Cannot be combined with --exit-zero or --exit-zero-on-warning |
| `--statistics` | After the summary, count every query: typed, partially typed, without rows, unparsed or skipped, and the variants of queries that have them |
| `--explain` | Under a type diagnostic, print the inference rule behind each column's type. The rule's id, reference and reasoning, for the type and the nullability |
| `--output-format {concise,full,json,github,sarif,gitlab}` | How diagnostics are printed. concise: file:line: [rule] message (the default; text is an alias); full: concise, then the source lines with what it reports underlined, the related locations and the fix; json: an array of objects with file, line, rule, severity, message, the start and end of what it underlines, the fix edits and the related locations; github: GitHub Actions annotations; sarif: a SARIF 2.1.0 log, for GitHub code scanning; gitlab: a GitLab Code Quality report. Summaries, --statistics and --explain are concise and full only. Env: SQLTY_OUTPUT_FORMAT |
| `--color {auto,always,never}` | Color concise and full output: auto (the default) colors a terminal, never with NO_COLOR and always with FORCE_COLOR; always; never. JSON, GitHub, SARIF and GitLab output is never colored |
| `--show-files` | Print the files SQLTy would check, and exit |
| `--show-settings` | Print the settings of the first file SQLTy would check, and exit |
| `-W, --watch` | Keep running: check again when a checked file, schema, query file or configuration changes. Concise and full output clear the screen before each check; other formats print one document per check. Ctrl+C exits 130 |
<!-- /generated:cli-options-check -->

With `--statistics`, the summary counts every query of the checked files, in
marked strings, helper calls and driver calls:

```text
Queries: 6 (2 typed, 1 partially typed, 1 without rows, 1 unparsed, 1 skipped) (fstring-skipped: 1)
Variants: 3 in 1 queries (2 typed, 1 partially typed, 0 without rows, 0 unparsed)
```

A query is typed when every column of its row type is known, and partially
typed when some column's type is not (`SELECT *` with no schema, an unknown
column). Unparsed queries are those the parser rejects, whether or not
[`unparsed-query`](rules/unparsed-query.md) is enabled. Skipped strings are
f-, t- and raw strings, and other `--sql` strings that are not plain literals,
counted by the rule that reports them, as are driver calls reported by
[`dynamic-query`](rules/dynamic-query.md) or
[`unchecked-query`](rules/unchecked-query.md), and calls that opt out of
them with an `Any` row type. Statements that return no rows,
such as `INSERT` without `RETURNING`, count as without rows.

A query with [variants](../guide/query-variants.md) counts once, by its worst
variant (unparsed, then partially typed, typed, without rows). The `Variants`
line, printed only when some query has variants, counts the variants
themselves, as coverage.py reports branches next to statements.

Rule severities come from `[tool.sqlty.rules]`, `-c` and `--error`/`--warn`/`--ignore`; see [Rules](rules.md).

Exit code: 1 if any diagnostic has severity `error`; warnings alone exit 0.
As in ty, `--exit-zero` always exits 0, `--error-on-warning` also exits 1 on
a `warn` diagnostic, and `--exit-zero-on-warning` keeps the default; combining
`--error-on-warning` with either of the others is an error (exit 2).

## `sqlty complete`

List the table, column and function names and the keywords that can be typed at a cursor
in a query string: one per line, as `label`, `kind`, `detail` and `sql_type` separated by
tabs, a line break in a snippet's `detail` written `\n`. The cursor is `FILE:LINE:COL`,
a 1-based line and a 1-based column in characters:

```text
$ sqlty complete app.py:12:30
id	column	u	INT
name	column	u	TEXT
```

A string completes exactly when `sqlty check` checks it, with the file's own
settings. The helpers of the paths after the cursor (default: the file's
directory) are read, so a configured or imported helper's query completes too.
Outside a checked query nothing is printed, and `--json` prints `null`.

<!-- generated:cli-usage-complete -->
```text
sqlty complete [OPTIONS] <FILE:LINE:COL> [PATHS]...
```
<!-- /generated:cli-usage-complete -->

<!-- generated:cli-options-complete -->
| Option | Description |
|--------|-------------|
| `FILE:LINE:COL` | The cursor: a Python file, a 1-based line and a 1-based column in characters |
| `--json` | Print a JSON object with the start and end the completion replaces, whether the list is incomplete, and the items with their label, kind, detail, SQL type and nullability, instead of one item per line |
<!-- /generated:cli-options-complete -->

## `sqlty breaking`

Check the queries and schema of two revisions across, as during a rolling
deploy: the queries of `--against` on the schema of `--head` (backward), and the
queries of `--head` on the schema of `--against` (forward). Prints what the other
schema breaks. `--against` is a git revision, a snapshot that `--save` wrote, a
directory of snapshots, or a schema file (see
[Baselines without git history](../guide/breaking-changes.md#baselines-without-git-history)):

```text
app/q.py:2: [unknown-column] column `bio` does not exist in `users` (backward: the queries of origin/main against the schema of the working tree)
Found 1 breaking change(s)
```

<!-- generated:cli-usage-breaking -->
```text
sqlty breaking [OPTIONS] [PATHS]...
```
<!-- /generated:cli-usage-breaking -->

<!-- generated:cli-options-breaking -->
| Option | Description |
|--------|-------------|
| `PATHS ...` | Files or directories to check, in both revisions (default: current directory) |
| `--project DIR` | Find the repository from DIR and check DIR when no path is named; the `sqlty` executable outside a Python environment looks for the project's .venv from DIR. Paths on the command line, --against and --save stay relative to the current directory |
| `--python PATH` | The Python environment both revisions are read with: an interpreter, a virtual environment or a sys.prefix directory, relative to the current directory |
| `--against BASELINE` | The baseline: a revision (a branch, tag, SHA or HEAD~1), a snapshot written by --save, a directory of snapshots (each checked), or a schema .sql file or directory (forward only, as it has no queries) |
| `--save PATH` | Write a snapshot of --head (its settings, schema and Python files) to PATH, a baseline for a later --against |
| `--head REF` | The new revision (default: the working tree, uncommitted changes included) |
| `--direction {backward,forward,both}` | backward: queries of --against on the schema of --head (migrate first); forward: queries of --head on the schema of --against (deploy first) |
| `--fix` | Apply the fixes of the migration rules to the new statements of the working tree's migrations, write the files, then report what remains |
| `-q, --quiet` | Print nothing; only the exit code tells |
| `--output-format {concise,full,json,github,sarif,gitlab}` | How findings are printed: concise (the default; text is an alias), full (concise, then the source lines with what it reports underlined), json (an array of objects with file, line, rule, severity, message, direction and against), github (GitHub Actions annotations, each at its severity), sarif (a SARIF 2.1.0 log, for GitHub code scanning) or gitlab (a GitLab Code Quality report). Env: SQLTY_OUTPUT_FORMAT |
| `--color {auto,always,never}` | Color concise and full output: auto (the default) colors a terminal, never with NO_COLOR and always with FORCE_COLOR; always; never. JSON, GitHub, SARIF and GitLab output is never colored |
| `-h, --help` | Print help (see a summary with '-h') |
<!-- /generated:cli-options-breaking -->

Exit code: 1 when a change breaks either direction with an `error` diagnostic, 2 for an unknown revision or
outside a git repository. See [Breaking schema changes](../guide/breaking-changes.md).

## `sqlty rule`

Print a rule's documentation, or list every rule with its default severity.

<!-- generated:cli-usage-rule -->
```text
sqlty rule [NAME]
```
<!-- /generated:cli-usage-rule -->

<!-- generated:cli-options-rule -->
| Option | Description |
|--------|-------------|
| `NAME` | Rule name, for example select-star |
| `-h, --help` | Print help |
<!-- /generated:cli-options-rule -->

## `sqlty skill`

Print an Agent Skill for coding agents (`sqlty` by default), list them, or write
them all into the directory your agent reads skills from. See
[Coding agents](../recipes/agents.md).

```bash
sqlty skill --install .claude/skills
```

<!-- generated:cli-usage-skill -->
```text
sqlty skill [OPTIONS] [NAME]
```
<!-- /generated:cli-usage-skill -->

<!-- generated:cli-options-skill -->
| Option | Description |
|--------|-------------|
| `NAME` | Skill to print (default: `sqlty`) |
| `--install DIR` | Write every skill to DIR/NAME/ instead of printing one |
| `--list` | List the skills and what each is for |
| `-h, --help` | Print help |
<!-- /generated:cli-options-skill -->

## `sqlty server`

Run the language server on standard input and output, for editors: diagnostics,
fixes, completion, hover, signature help and go to definition as you type. See [Editors](../recipes/editors.md).

<!-- generated:cli-usage-server -->
```text
sqlty server [OPTIONS]
```
<!-- /generated:cli-usage-server -->

<!-- generated:cli-options-server -->
| Option | Description |
|--------|-------------|
| `--python PATH` | The Python environment the sources are read with: an interpreter, a virtual environment or a sys.prefix directory, relative to the current directory |
| `-h, --help` | Print help |
<!-- /generated:cli-options-server -->

## `sqlty version`

Print `sqlty <version>` and exit. `sqlty --version` does the same. `--output-format json` prints
the version, the commit SQLTy is built from and the target, for tools that read them.

<!-- generated:cli-usage-version -->
```text
sqlty version [OPTIONS]
```
<!-- /generated:cli-usage-version -->

<!-- generated:cli-options-version -->
| Option | Description |
|--------|-------------|
| `--output-format {text,json}` | text: `sqlty VERSION`; json: the version, the commit it is built from and the target |
| `-h, --help` | Print help |
<!-- /generated:cli-options-version -->

## Other entry points

| Command | Description |
|---------|-------------|
| `python -m sqlty.magic FILE` | Print the source the [magic codec](../guide/magic-codec.md) produces for `FILE` |

## Environment variables

| Variable | Effect |
|----------|--------|
| `SQLTY_CONFIG_FILE` | Default for `--config-file`; ignored with `--isolated` |
| `SQLTY_OUTPUT_FORMAT` | Default for `--output-format` of `check` and `breaking`: `concise` (or `text`), `full`, `json`, `github`, `sarif` or `gitlab`; the flag wins |
| `NO_COLOR` | Any non-empty value turns off color for `--color auto`, the default |
| `FORCE_COLOR` | Any non-empty value colors concise and full output for `--color auto` when standard output is not a terminal; `NO_COLOR` wins |
| `SQLTY_NO_MAGIC` | Any non-empty value (even `0`) stops `sqlty.magic` from registering the magic codec on import |
