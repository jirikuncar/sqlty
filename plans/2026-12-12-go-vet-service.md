# sqlty-vet without cgo

Requirements: `r[hosts.go.install]`, `r[hosts.go.service]`, `r[hosts.go.service.version]`,
`r[hosts.service]`, `r[core.panics]`. Removes `r[hosts.ffi]`.

Today `go/engine` links `rust/target/release/libsqlty_ffi.a` with cgo: the release ships
`sqlty-vet` only for macOS and glibc Linux (packaged as `*-linux-musl`), and the
golangci-lint plugin builds only from a checkout. The `.a` is 255 MB per platform, too big
for a module zip. The `sqlty` executable already ships for all six platforms (static musl
Linux, macOS, Windows), so Go asks it over a pipe, as esbuild's JavaScript API asks its
binary (`--service=VERSION`, refused on a version mismatch).

## Hosts

- `sqlty-cli`: hidden `service VERSION` command, beside the hidden
  `generate-shell-completion` (so not in `r[cli.commands]`). The `Project` logic and
  panic guard of `sqlty-ffi` move there; workspaces are kept per `root`. `sqlty-ffi` is
  deleted; `rust/crates/sqlty-ffi/tests/ffi.rs` becomes
  `rust/crates/sqlty-cli/tests/service.rs`, and `r[hosts.parity.settings]` and
  `r[hosts.go.functions]` cite it.
- Python package: its `sqlty` runs the same CLI, so `uv tool install sqlty` serves too.
- `go/engine`: `engine.go` (cgo) becomes a pipe client of about the same size, with a
  `Version` constant that `scripts/bump_version.py` writes; `engine_js.go` (playground) is
  unchanged. A version mismatch or missing `sqlty` makes the analyzer return an error (go vet
  prints it and exits 1), once per package. `go/analyzer` is otherwise unchanged.
- Checkout builds: `make go-lib` becomes a build of `sqlty-cli` put first on `PATH` for
  `go-test`, `go-vet`, `go-lint`; its version equals the constant, so tests and the CI `go`
  job pass the version check.
- Release: one job cross-compiles `sqlty-vet` with `CGO_ENABLED=0` for the six platforms;
  the four-runner cgo build and `scripts/build_sqlty_vet.sh` go away. The `sqlty-vet`
  formula depends on `sqlty`.
- Go action: installs `sqlty` from the npm `@sqlty/cli-<os>-<arch>` tarball (sha512
  integrity from the registry) beside `sqlty-vet`, on Windows too; test-go-action adds a
  Windows runner.
- `scripts/check_spec.py`: `hosts.service` joins `COVERAGE`, reading the service's ops.
- Docs and records: `docs/recipes/go.md` (install, golangci-lint `version:`),
  `docs/installation/go.md` (FAQ "Why not go install"), `go/README.md`, `DEVELOPMENT.md`,
  `homebrew/README.md`, `skills/sqlty/SKILL.md`, `.claude/skills/release/SKILL.md`,
  `scripts/check_sqlty_vet.sh`, `tests.yml` `go` job, THREAT_MODEL.md (Go row: `sqlty
  service`, `PATH` lookup), adr/0022 and adr/0024 amended with the code.

Tests: `service.rs` (ops, invalid request, panic keeps serving, version refusal),
`go/engine/engine_test.go` (mismatch and missing messages, relative `PATH` refused), a CI
step `CGO_ENABLED=0 go build ./...` and `golangci-lint custom` with `version:` against the
pushed tag in test-go-action.

## Budget

`r[perf.sql]` is unchanged: the engine's work per query is the same. The host adds one
pipe round trip per question (about 31 µs locally on 1 KB lines) and one `sqlty` start per
package. Measured with a script in `benchmarks/` against cgo on the same commit, output
compared byte for byte, vettool CPU and wall:

- one package of 2,000 queries (cgo today: 337 ms);
- 200 packages of 5 queries, with the native `sqlty`, the npm launcher and the uv-installed
  Python `sqlty`.

Acceptance: native at most 1.25x cgo in both. Over that, a file's queries go in one request.

## Out of scope

- An executable path other than `PATH` (setting, environment variable).
- A wasm engine for builds without the executable.
- Byte offsets answered for Go (`go/engine/query.go` converts UTF-16 today).

## Risks

- Version skew between the Go module and the installed `sqlty`: refused with the install
  line, never answered by a different engine.
- Trust: `sqlty-vet` now executes the `sqlty` on `PATH`. Relative entries are refused
  (`exec.LookPath`'s `ErrDot`). An activated project `.venv` that holds `sqlty` runs that
  environment's Python; that is the user's own environment, as `uvx sqlty` is.
- Memory: one engine per parallel `go vet` package process, as with cgo today.

## Open questions

1. Keep shipping prebuilt `sqlty-vet` archives and the formula (recommended: one cheap
   cross-compile job, and some users install tools with Homebrew), or ship `go install`
   only?
