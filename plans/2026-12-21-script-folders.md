# Same-stem modules in script folders

`r[hosts.python.types.script-folders]`. Today the first name `Packages::names` gives a
module of a folder without `__init__.py` is its bare stem, indexed project-wide, so
`scripts/helpers.py` and `tools/helpers.py` both claim `helpers` and the last one read wins
for every importer.

## Design

- `Workspace::folder`: a module whose first name has no dot, which is no `__init__.py` and
  whose folder is neither the project's directory (the current directory without a
  configuration) nor its `src`, belongs to that folder; its bare stem stays out of the
  shared and project indexes.
- `HelperIndex::overlay`: per folder, its modules by bare stem over the index of the file's
  settings, built on first use and kept until that index or a module changes. Helper names
  and patterns are the underlying index's unless the folder defines new helpers.
- The language server, `--watch` and named-files runs go through the same `Workspace`, so
  they agree (`r[hosts.parity]`); Go and TypeScript have no module index.

## Cost

One overlay per script folder, holding only that folder's modules, so building all of them
is linear in the modules. Nothing changes per query. `make bench-ab` on the synthetic
projects, and the `script_folders` shape of `bench_project.py` (one `helpers.py` and
`run.py` per folder) in the linear-scaling instruction count.

## Out of scope

- Folders without `__init__.py` nested in a script folder (implicit namespace packages).
- `[[functions]]` `import-path` lookup, which already reads from the configured roots.

## Risks

- A bare-stem import of another folder's module that binds today stops binding (no row
  type, helper or driver alias from it), so a project relying on it gets fewer reports.

## Decided

- 2026-12-21: stacked on `fix/per-project-index`; each folder's overlay is
  `HelperIndex::overlay` over the project's index.
- 2026-12-21: an importer outside the folder never binds its bare stem, as CPython. The
  bare-stem carve-out of `r[cli.check-named-files]` (branch
  `spec/named-files-follow-imports`) goes when both land.
