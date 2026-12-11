# Every query checked or reported

Requirements: `r[hosts.python.marker.drivers]`, `r[hosts.python.marker.variants]` (changed),
`r[cli.check-statistics]` (new). Read and still true: `r[hosts.python.marker.helpers]`,
`r[hosts.python.marker.psycopg-sql]`, `r[hosts.python.marker.no-marker]`, `r[cli.parallel]`.

## Verified on main 67845c1

Of the reproducer's rows, driver calls without a marker (#2116), a `NewType` across modules
(#2113), a `[[functions]]` helper in its own module (#2105) and an inline conditional in
`.format()` (#2114) are fixed. Left:

| Case | Today | Spec |
|------|-------|------|
| Driver call whose query is a composition, a `+` concatenation or variants | silent | checked, or `unchecked-query` |
| Driver call whose query is a parameter, an f-string or a call result | silent | `dynamic-query` (off by default) |
| Fragment from a function imported from another module | `dynamic-query` | variants |
| `--statistics` | skips driver calls and statements without rows; a variant counts as a query | every query once |

On the reproducer `--statistics` prints 4 queries (variants counted), not 6.

## Design

- **Driver calls.** `drivers::find_in` keeps finding the receiver and the parameters; the
  query argument goes through the helper path (`calls.rs` `Built`: literal, compose, variants,
  `dynamic`/`unchecked`). One function evaluates a query argument for both, so they cannot
  drift. Parameters are checked per variant as for helpers.
- **Imported fragment functions.** `HelperIndex::fragment` resolves constants only. Add the
  lookup of an undecorated top-level function of another module (`ModuleTree`), and let
  `Walk::call` follow it with the callee's `Source` as its frame, under the same `CALLS`
  limit. A variant chosen in another module is labelled `(variant: line N of module)`.
- **Statistics.** Count from the sites `check` builds (helper, driver, marked), not a
  second scan, so a query `check` reads cannot be missed. One bucket per site; variants
  fold to the worst. A statement without rows gets its own bucket. Output:
  `Queries: 6 (0 typed, 3 partially typed, 3 without rows, 0 unparsed, 0 skipped)`.

## Hosts

CLI and `sqlty server` share `sqlty-python`; the wasm playground skips driver calls today
and keeps doing so. `--statistics` is CLI only. `breaking` diffs `check` diagnostics, so
it gains the driver-call queries with no change.

## Budget

Driver-call queries that were silent now get parsed and typed: per-query cost is the
existing `analyze_query`, so the 100 us budget holds per query; the count of queries
rises. The fragment lookup is one hash lookup per called name, bounded by `CALLS`.
Measured with `make bench-ab` on synth p10k/p50k and the corpus (CPU, RSS, x1 and x4),
plus a scaling run on a module of 10k driver calls with concatenated queries.

## Out of scope

- Receivers sqlty cannot see (untyped `self.db`, a parameter without annotation): not a
  driver call, so not a query sqlty can count. "100%" means 100% of what `check` reads.
- Named queries in `.sql` files in `--statistics`.
- The wasm playground's driver calls.

## Risks

- New `unchecked-query` warnings (default `warn`) on driver calls whose composition the
  model cannot read, such as `sql.SQL(variable)`. These are the silent gaps the objective
  names; release notes say so.
- Docs: `docs/reference/cli.md` (statistics paragraph) and `docs/guide/query-variants.md`
  ("counts each variant as a query") change.
