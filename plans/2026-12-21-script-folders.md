# Same-stem modules in script folders

`r[hosts.python.types.script-folders]`. Today every module of a folder without
`__init__.py` is also indexed by its bare stem project-wide (`Packages::checked_roots` adds
each such folder as a root), so `scripts/helpers.py` and `tools/helpers.py` both claim
`helpers` and the last one read wins for every importer.

## Design

- `Packages::names` keeps a folder's bare stems out of the project-wide names unless the
  folder is the project's directory, its `src`, or a package root; it returns them apart as
  the folder's own names.
- The index gains one overlay per such folder: its own modules by bare stem, over the shared
  index, as `fix/per-project-index` layers a project's modules (`Builder::build_over`). A
  module of the folder is checked against its overlay; folders with no importer of a
  sibling stem get none.
- The language server, `--watch` and named-files runs go through the same `Workspace`, so
  they agree (`r[hosts.parity]`); Go and TypeScript have no module index.

## Cost

One overlay per script folder, holding only that folder's modules, so building all of them
is linear in the modules. Nothing changes per query. `make bench-ab` on the synthetic
projects and a new bench-ci shape with 1,000 folders of `helpers.py` + `run.py`.

## Out of scope

- Folders without `__init__.py` nested in a script folder (implicit namespace packages).
- `[[functions]]` `import-path` lookup, which already reads from the configured roots.

## Risks

- A bare-stem import of another folder's module that binds today stops binding (no row
  type, helper or driver alias from it), so a project relying on it gets fewer reports.

## Open questions

1. Base: (a) stack on `fix/per-project-index` and reuse its overlay (recommended), or (b) a
   separate overlay on main, merged with it later.
2. An importer outside the folder: (a) never binds the bare stem, as CPython (recommended,
   and the named-files carve-out in `r[cli.check-named-files]` then goes), or (b) binds it
   when only one folder holds that stem, as today.
