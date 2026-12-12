# sqlty-vet without cgo

Requirements: `r[hosts.go.install]`, `r[hosts.go.service]`, `r[hosts.go.service.version]`,
`r[hosts.service]`, `r[cli.commands]`. Removes `r[hosts.ffi]`.

Today `go/engine` links `rust/target/release/libsqlty_ffi.a` with cgo: the release ships
`sqlty-vet` only for macOS and glibc Linux (packaged as `*-linux-musl`), and the
golangci-lint plugin builds only from a checkout. The `.a` is 255 MB per platform, too big
for a module zip. The `sqlty` executable already ships for all six platforms (static musl
Linux, macOS, Windows), so Go asks it over a pipe, as esbuild's JavaScript API asks its
binary (`--service=VERSION`, refused on a version mismatch).

## Hosts

- `sqlty-cli`: hidden `service VERSION` command; the `Project` logic of `sqlty-ffi`
  (open, query, severities, suppress) moves there. `sqlty-ffi` is deleted.
- Python package: its `sqlty` runs the same CLI, so `uv tool install sqlty` serves too.
- `go/engine`: `engine.go` (cgo) becomes a pipe client of the same size; `engine_js.go`
  (playground) is unchanged. `go/analyzer` is unchanged.
- Release: one job cross-compiles `sqlty-vet` with `CGO_ENABLED=0` for the six platforms;
  the four-runner cgo build and `scripts/build_sqlty_vet.sh` go away. The `sqlty-vet`
  formula depends on `sqlty`; the Go action installs both.
- Docs: `docs/recipes/go.md` install and golangci-lint sections, `docs/installation/go.md`.
- ADRs: 0022 (packaging) and 0024 (engine reached through `sqlty-ffi`) amended.

## Budget

`r[perf.sql]` is unchanged: the engine's work per query is the same. The host adds one
pipe round trip per question, measured at about 31 µs locally on 1 KB JSON lines. On a
package of 2,000 queries the cgo `sqlty-vet` takes 337 ms (vettool alone, median of 8).
Measure the service build on the same package, both builds from the same commit, with
output compared byte for byte; a cost over 1.25x is a reason to send a file's queries in
one request.

## Out of scope

- An executable path other than `PATH` (setting, environment variable).
- A wasm engine for builds without the executable.

## Risks

- Version skew between the Go module and the installed `sqlty`: refused with the install
  line (`r[hosts.go.service.version]`), never answered by a different engine.
- One `sqlty` process per `go vet` package process: `go vet` runs packages in parallel, so
  peak memory is one engine per parallel package, as with cgo today.

## Open questions

1. Keep shipping prebuilt `sqlty-vet` archives and the formula (recommended, since
   `go install` needs Go only but some users install tools with Homebrew), or ship
   `go install` only?
