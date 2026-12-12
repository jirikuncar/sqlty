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
| Fragment from a function imported from another module | silent (`dynamic-query` when on) | variants |
| `--statistics` | skips driver calls and statements without rows; a variant counts as a query | every query once |

On the reproducer `--statistics` prints 4 queries (variants counted), not 6.

## Design

- **Driver calls.** `drivers::find_in` keeps finding the receiver and the parameters; the
  query argument goes through the helper path (`calls.rs` `Built`: literal, compose, variants,
  `dynamic`/`unchecked`). One function evaluates a query argument for both, so they cannot
  drift. Parameters are checked per variant as for helpers.
- **Imported fragment functions.** `HelperIndex::fragment` resolves constants only. Add the
  lookup of an undecorated top-level function of another module (`index::Tree`), and let
  `Walk::call` follow it, for a bare name and a dotted `module.function`, with the callee's
  `Source` as its frame, under the same `CALLS` limit. A variant chosen in another module is labelled `(variant: line N of module)`.
- **Statistics.** Count from the sites `check` builds (helper, driver, marked), not a
  second scan, so a query `check` reads cannot be missed. One bucket per site; variants
  fold to the worst, and are also counted on a `Variants:` line, as coverage.py reports
  branches apart from statements. A statement without rows gets its own bucket. Output:
  `Queries: 11 (2 typed, 2 partially typed, 3 without rows, 1 unparsed, 3 skipped) (fstring-skipped: 1, ...)`.

## Hosts

CLI, `sqlty server` and the wasm playground share `sqlty-python` `check::diagnostics`, so
all three gain the driver-call queries (`r[hosts.parity]`); a wasm test in
`rust/crates/sqlty-wasm/tests/analyze.rs` covers a composed driver call. `--statistics` is
CLI only. `breaking` diffs `check` diagnostics, so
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

## Risks

- New `unchecked-query` warnings (default `warn`) on driver calls whose composition the
  model cannot read, such as `sql.SQL(variable)`. These are the silent gaps the objective
  names; release notes say so.
- Docs and tests that state the old behaviour change with the code:
  `docs/reference/cli.md` (statistics paragraph, generated `--statistics` row from
  `args.rs`), `docs/guide/query-variants.md` ("counts each variant as a query"),
  `docs/guide/parameters.md` (driver query forms), and the old `Queries:` lines in
  `rust/crates/sqlty-cli/tests/cli/check.md`, `discovery.md`, `tests/test_cli.py`,
  `tests/test_helpers.py`.
- `rust/crates/sqlty-cli/tests/cli/statistics.md` is red on the spec branch until the code
  lands (trycmd has no xfail).
