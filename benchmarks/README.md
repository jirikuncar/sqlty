# Benchmarks

The scripts other than `ab.py` and `go_vet.py` (which build their own native binaries) need the release extension:
`uv run maturin develop --release --manifest-path rust/crates/sqlty-ext/Cargo.toml`.

| Script | What it measures | Make target |
|--------|------------------|-------------|
| `bench_project.py` | A generated large project: CLI wall time and peak RSS, and the language server's latency (`lsp.py`) | `make bench-project`, `make bench-ci`, `make bench-baseline` |
| `ab.py` | `sqlty check` of a base ref vs the working tree, interleaved: CPU, wall, RSS, output identity, CPU per query across scales | `make bench-ab` |
| `go_vet.py` | `go vet -vettool=sqlty-vet` of a base ref vs the working tree over 1 to 32 copies of `go/analyzer/testdata` packages: CPU, wall, output identity | `make bench-go-vet` |
| `corpus.py` | `sqlty check` on pinned real repositories: wall time, peak RSS, diagnostics per rule | `make bench-corpus` |
| `test_benchmarks.py` | Each query kind, the schema load, `rewrite_source`, `check_source`, and completion at 50, 540 and 5000 tables, through CodSpeed | `make bench-codspeed` |

## The synthetic project

`synth.py` writes a deterministic project (seeded) into a temp directory at run
time; nothing is committed. `param-types` is on. `full` is 10,000 Python files, 3,000 queries and a
500-table schema (ALTERs, views, an enum with `ADD VALUE`, a domain, CHECK
constraints, functions, `SET search_path`). `ci` is 8,000 files, 2,400 queries
and 400 tables. Queries cover joins and left/right/full outer joins, CTEs
(also recursive), `LATERAL`, `jsonb_build_object`/`jsonb_agg`, aggregates,
Literal-typed enum columns, views, functions, psycopg `execute` with `%s`,
`%(name)s` and `= ANY(%s)`, `TypedDict`, dataclass and tuple row types, `SQL[T]`
wrappers, bare `--sql` strings (for `rewrite`) and marked helpers
(`fetch_all`, `execute`).

## Metrics

Each is run in a fresh process; wall time is the median and peak RSS the
maximum of `--repeats` runs (RSS from `wait4` of that child).

- `check`: `sqlty check` over the project.
- `rewrite_check`, `strip_check`, `format_check`: `sqlty rewrite`, `strip` and `format`
  with `--check` (no files change).
- `breaking`: `sqlty breaking --against HEAD` after three new schema statements, at most
  three runs: each checks out the baseline.
- `precommit`: `sqlty check` of 5 modules with queries, as a pre-commit hook passes them.
- `precommit_rewrite`: `sqlty rewrite` of 5 modules with bare `--sql` strings, which it
  writes; they are restored after each run.
- `precommit_fix`: `sqlty check --fix` of the 5 modules with bare `--sql` strings, which it
  wraps; they are restored after each run.
- `complete`: `sqlty complete` at a table name in a module of 100 queries.
- `sql_files`: `sqlty check` of 500 aiosql query files (3 queries each) beside 200 modules.
- `lsp_open`: `sqlty server` from `initialize` to the first diagnostics of an open
  module of 100 queries; RSS of the server.
- `lsp_edit`, `lsp_edit_p95`: a full-text change of that module to its diagnostics,
  median and p95 of 20 edits.
- `lsp_hover`, `lsp_completion`, `lsp_definition`: request to response on a table name,
  total of 100 hovers, 20 completions and 100 definitions.
- `lsp_highlight`: the semantic tokens of that module, total of 20 requests.
- `lsp_code_action`: the code actions of the whole module, total of 20 requests.
- The `lsp_*` times are the median of 3 servers, since one server's
  latency varies by up to 60% from run to run on a CI runner; `lsp_open`'s RSS is the largest.
- `watch_py_edit`, `watch_schema_edit`: `sqlty check --watch --output-format json` from a
  write of the 100-query module, or of the schema, to the result it prints, median of 10
  writes each, then of 3 watchers. A `.py` write checks again only the modules that may
  read it.
- On Linux the requests also report `cpu_s`, the server's CPU time over them, and the
  budget compares that instead of `wall_s`: the round trip adds the client's JSON parsing
  and thread wake-ups, which read up to 40% apart between GitHub runner types after
  calibration.
- `schema_load`: parse the 400-500 table schema through one `analyze_select`.
- `schema_load_unresolved_alters`: 2000 tables plus 2000 `ALTER TABLE` on tables
  that do not exist.
- `schema_load_5000`: the synthetic schema at 5000 tables, the size completion must
  survive. Its RSS bounds the catalog and its name index.
- `check_empty`: `sqlty check` of the project's configuration and schema alone, its
  startup and schema load.
- `micro_us`: microseconds per `analyze_select` / `analyze_params` call for each
  query kind, schema cached.
- `python_us_per_file`: Python type inference per file in microseconds (mean, median,
  p99, max): `check_source` of the file, schema cached, minus the SQL inference of each
  of its queries, timed as `check_source` of a module holding only that query minus one
  holding none. That share also counts the per-call work of a one-query module, so
  the Python figure is a lower bound. `ruff_mean` is `ruff check` of the project on one
  thread per file, startup subtracted.

The scenarios from `precommit` on run 3 times, not `--repeats`: they are short, and a
run over budget is measured again.

```bash
make bench-project                                              # full size, JSON on stdout
uv run python benchmarks/bench_project.py --size full --keep /tmp/big  # keep the project
uv run python benchmarks/bench_project.py --size ci --exe path/to/sqlty  # a native binary
```

## CI budget

The `bench` job in `.github/workflows/tests.yml` builds the release extension
and runs `make bench-ci` (about 20 s). It fails when inference is over its budget
([spec/perf.md](../spec/perf.md)): SQL when any query kind's `analyze_query` (one parse
typed for columns and parameters) is slower than a database round trip (100 µs,
scaled by the calibration loop over its 20 ms), Python when the `python_us_per_file` mean is over
`ruff_mean`. It also fails when a metric is over its budget in `baseline.json`:

- **Times** are divided by a calibration loop (a fixed pure-Python loop, best of
  5) timed in the same run, so a faster or slower runner moves baseline and
  result together. Tolerance is +50% (`--time-tolerance`). This beats comparing
  against `main` in the same job: no second build, and the baseline is a
  reviewable file. Its weakness is that a Python loop does not scale exactly
  like Rust code, hence the generous tolerance.
- **Peak RSS** is compared as is, +25% (`--rss-tolerance`).
- Times under 5 ms are reported, not budgeted. The per-kind micro timings are
  budgeted only by the round trip above: their calibrated sums read up to 1.5x apart
  between runner types, the whole tolerance.
- A run over budget is measured again, up to three runs in all: another job on
  a shared runner can slow one run, and only the last run fails the job.
- A metric missing from the baseline is reported, not budgeted, and named on
  stderr: record the baseline again (below) after adding one.
- The baseline is keyed by platform and size (`Darwin-ci`, `Linux-ci`). With no
  entry for the runner's platform the check passes and says so.

## One query

`one_query_us` is microseconds for `check_source` of a module holding one typical
query of `one_query.sql` (point select, 3-table join, insert with parameters,
aggregate), as `sqlty rewrite` types it, schema cached: what `sqlty check` spends per
query, SQL and Python inference together. With `--compare`, `one_query_instructions`
counts the instructions of one such check under valgrind (cachegrind) and fails the job
when any is over the round trip, 900,000 instructions (`.claude/rules/performance.md`).
`scaling_instructions` counts one check of each `scaling_queries` shape at 120 and 480
parts (columns read, predicates, grouping keys) and fails the job when 4 times the parts
cost over 4.6 times the instructions: a quadratic pass shows there long before it is
visible in time. Without valgrind both counts are skipped and said so.
`make bench-rust ARGS=one_query` times the same queries in Rust, with size sweeps
(joins, selected columns, `IN` list items, `GROUP BY` keys).

## Updating the baseline

After an intended change in speed or memory, on the machine type you want to
budget (CI is Linux: download the `bench-result` artifact of a green run, or run
on Linux), do:

```bash
make bench-baseline   # rewrites this platform's entry in benchmarks/baseline.json
```

Commit `baseline.json` with the change that moved the numbers. To add the
`Linux-ci` entry, put the `bench-result` artifact's JSON under that key.

## CodSpeed

The `bench` job in `.github/workflows/tests.yml` runs `test_benchmarks.py` under
[CodSpeed](https://codspeed.io) on every push to `main`, on ready pull requests and in
the merge queue, and comments the change per benchmark on the pull request.

The upload needs the repository enabled on codspeed.io, and the job only measures
once the repository variable `CODSPEED` is `true`. Until then it runs each benchmark
once, unmeasured, so a broken benchmark still fails the pull request.

- It runs in simulation mode, which counts instructions instead of timing them. The
  engine is CPU-bound, so the count follows its speed, and it does not move with the
  load of a shared runner the way wall time does.
- The benchmarks reuse `synth.py`: the query kinds of the CI budget against its
  400-table schema, loaded once with `core.load_schema`, plus that schema's load and
  a module of every kind through `rewrite_source` and `check_source`.
- Locally, `make bench-codspeed` times them as plain pytest. Do not compare rows by
  the `Time (best)` column: pytest-codspeed 5.0.3 divides it by the iteration count
  twice. Use `make bench-rust` to compare a branch locally.

```bash
make bench-codspeed
uv run pytest benchmarks/ --codspeed -p no:randomly --no-cov -k check_source  # one benchmark
```

## Real repositories

`corpus.py` clones the repositories it pins (shallow, at one commit), writes a
`sqlty.toml` for each and runs `sqlty check`:

- `django`: no queries, so it measures what SQLTy costs on a large codebase that
  does not use it.
- `goalert`: sqlc query files over its migration-built schema.
- `liberapay`: raw SQL through postgres.py's `db.one`/`db.all`, called on an
  attribute SQLTy cannot type, so no query is found yet.

The `Real repositories` workflow runs it weekly and on pull requests that change it,
and shows the table in the job summary. Diagnostic counts that differ from
`corpus.json` are listed, not failed: a fix moves them as a regression does. A crash
or an `internal-error` fails. After an intended change, or when bumping a commit:

```bash
make bench-corpus ARGS=--update   # rewrites corpus.json
```
