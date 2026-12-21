# Named files follow imports

Requirements: `r[cli.check-named-files]`, `r[cli.check-named-files.redundant-optional]`,
`r[cli.pre-commit]`, `r[editor.lsp.redundant-optional]`.

## Why

`sqlty check FILE` reads only the named files, so helpers, row types, fragments and driver
aliases of other modules are unknown and their queries pass silently. The pre-commit hook
names the staged files, so every commit checks less than `sqlty check .` does. mypy, pyright
and ty follow imports from the named files and report only those; SQLTy does the same.

## Stages

1. Hook: `--force-exclude` on `sqlty-check` and `sqlty-rewrite` (ruff-pre-commit's entries
   carry it).
2. CLI: `Workspace::open` follows the imports of named `.py` files: a breadth-first queue
   over each read module's import targets (`Source::targets`), resolved against the
   configuration directory, its `src` and the package root; reached modules join the index
   but not `order`. Module names come from the project directory as root, so a directory
   without `__init__.py` resolves as in `check .`. Excludes and gitignore apply to reached
   modules; installed packages are never read.
3. `redundant-optional` off for named-files runs (a `Workspace` mode, not a flag on the
   rule).
4. Language server: a buffer's `redundant-optional` uses the `needed` fields of the
   workspace modules that import the row type's module (reverse imports, the
   `forget_readers` word prefilter), checked once and cached until they change.

## Hosts

Only the CLI and the language server open a `Workspace`; the server opens its root, so only
stage 4 changes it. `sqlty.core`, WebAssembly and `sqlty-vet` check the sources they are
given: unchanged (`r[hosts.parity]` compares one source with its modules given).

## Inputs

Import cycles (visited set), deep import chains (iterative queue), a module imported
under many names (read once by resolved path), an import of a huge or non-UTF-8 module
(the same limits and `unreadable` handling as a walked file, reported only when named).

## Cost

Per named file: one read and parse per module reached, no checks of them; linear in modules
reached, read one after another. `bench-ci`'s `precommit` scenario times named files;
its linear-scaling check gains `import_chain`, one named file at the head of a chain of 4x
the modules.
Project runs are unchanged: nothing to follow when the walk already read every module.

## Out of scope

Following imports into installed packages; `.pyi` stubs beyond `stub-paths`.

## Open questions

1. Should a named-files run warn once that `redundant-optional` was skipped when the rule
   is enabled? (Recommended: no, ruff and mypy stay silent on rules they cannot decide.)
