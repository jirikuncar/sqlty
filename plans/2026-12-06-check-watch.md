# `sqlty check --watch`

> **Status:** Stage 1 shipped ([#1948](https://github.com/jirikuncar/sqlty/pull/1948)); stage 2 in review; stage 3 to do.

Issue [#1867](https://github.com/jirikuncar/sqlty/issues/1867). `check --watch` keeps
running after the first check and checks again when a watched file changes.

## Stage 1: the loop

- `--watch`/`-W` on `check`; it conflicts with `--show-files`, `--show-settings`,
  `--add-ignore` and `--update-baseline`.
- `Host::watch` gives the events of the checked roots, the schema files, the config files
  read and the query files, or `None` when the host cannot watch.
- The native host watches with `notify`, debounced: a batch ends after 10 ms without an
  event, or 3 s after its first.
- Each batch runs `Workspace::changed()` and the check again. Text output clears the
  screen first; JSON, SARIF and GitHub output print one document per run.
- Events under excluded or gitignored paths start no run.
- Ctrl+C exits 130.
- Tests: a Rust test drives a scripted session through a fake `Host::watch` (edit a module,
  edit the schema, add, delete and rename a file, change the config exclude), and each step
  prints what a fresh `sqlty check` prints.

## Stage 2: incremental `.py` edits

- A batch that changes only `.py` files calls `Workspace::update` per file instead of
  `Workspace::changed()`.
- `--fix --watch` fixes on each change and settles after its own writes.

## Stage 3: cached module results

- Per-module results are cached by text, settings and helper index, and dropped on a
  schema or config change; a `.py` change checks again only the modules it can affect.
- `redundant-optional` filtering stays correct across modules.
- bench-ci gains `watch_py_edit` and `watch_schema_edit`.
- `docs/reference/cli.md` and `docs/guide` mention watch mode.
