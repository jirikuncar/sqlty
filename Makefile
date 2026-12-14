# Discover all example directories automatically (excluding hidden and magic_codec directories)
# magic_codec uses "# coding: sqlty" which type checkers cannot decode
EXAMPLE_DIRS := $(shell find examples -mindepth 1 -maxdepth 1 -type d ! -name ".*" ! -name "magic_codec")

# Zensical is pinned only here (CI runs `make docs`), outside the project dependency groups
ZENSICAL := uv run --no-sync --with zensical==0.1.0 zensical

.PHONY: help
help:
	@awk -F':.*## ' '/^# --- /{gsub(/# --- | ---/, ""); printf "\n%s:\n", $$0} /^[a-z0-9-]+:.*## /{printf "  %-22s %s\n", $$1, $$2}' $(MAKEFILE_LIST)

# --- Development ---

.PHONY: install
install:  ## Install every dependency group
	uv sync --all-groups

.PHONY: hooks-install
hooks-install:  ## Install the prek git hook
	uv run prek install

.PHONY: hooks
hooks:  ## Run every prek hook on all files
	uv run prek run --all-files

.PHONY: typecheck
typecheck:  ## mypy and ty on src and examples (the prek hooks)
	uv run prek run --all-files mypy ty typecheck-examples

.PHONY: typecheck-examples
typecheck-examples:  ## mypy and ty on each example (except magic_codec)
	@for dir in $(EXAMPLE_DIRS); do \
		echo "  -> $$dir"; \
		uv run mypy $$dir || exit 1; \
		uv run ty check $$dir || exit 1; \
	done

# --- Testing ---

.PHONY: test
test:  ## All tests, then the timing tests
	uv run pytest
	$(MAKE) test-timing

.PHONY: test-timing
test-timing:  ## The tests that measure wall time, alone and in order
	uv run pytest -m timing -n 0 -p no:randomly

.PHONY: test-unit
test-unit:  ## Unit tests only (no e2e, no mdtest)
	uv run pytest tests/ --ignore=tests/e2e --ignore=tests/mdtest -q

.PHONY: test-mdtest
test-mdtest:  ## mdtests: each crate's assertions, then the codec's in pytest
	cd rust && cargo test -p sqlty-sql -p sqlty-python -p sqlty-format --test mdtest
	uv run pytest tests/mdtest/ docs/ python/README.md skills/ -q

.PHONY: test-e2e
test-e2e:  ## End-to-end tests only
	uv run pytest tests/e2e/ -v

.PHONY: test-coverage
test-coverage:  ## Each package's own tests with coverage and its gate (PACKAGES="python sqlty-sql" for some); needs a nightly toolchain with llvm-tools and cargo-llvm-cov
	scripts/coverage.sh $(PACKAGES)

.PHONY: update-mdtest
update-mdtest:  ## Update mdtest assertions with actual values
	cd rust && MDTEST_UPDATE=1 cargo test -p sqlty-sql -p sqlty-python -p sqlty-format --test mdtest
	uv run pytest tests/mdtest/ docs/ python/README.md skills/ tests/test_docs.py --update-mdtest -v

# --- Benchmarks ---

.PHONY: bench-project
bench-project:  ## Full-size synthetic project (10k files); needs a release build
	uv run python benchmarks/bench_project.py --size full

.PHONY: bench-ci
bench-ci:  ## CI-size project; exits 1 when over the budget in benchmarks/baseline.json
	uv run python benchmarks/bench_project.py --size ci --repeats 7 --compare --out bench-result.json

.PHONY: bench-ab
bench-ab:  ## Interleaved A/B of `sqlty check`, BASE (default origin/main) vs the working tree; extra args via ARGS=
	uv run python benchmarks/ab.py --base $(or $(BASE),origin/main) $(ARGS)

.PHONY: bench-go-vet
bench-go-vet:  ## Interleaved A/B of `go vet` with sqlty-vet, BASE (default origin/main) vs the working tree
	cd go/analyzer/testdata && go mod download
	uv run python benchmarks/go_vet.py --base $(or $(BASE),origin/main) $(ARGS)

.PHONY: bench-baseline
bench-baseline:  ## Re-record the CI-size baseline for this platform
	uv run python benchmarks/bench_project.py --size ci --repeats 7 --update-baseline

.PHONY: bench-corpus
bench-corpus:  ## sqlty check on pinned real repositories (clones them); extra args via ARGS=
	uv run python benchmarks/corpus.py $(ARGS)

.PHONY: bench-codspeed
bench-codspeed:  ## The benchmarks CodSpeed measures in CI, timed locally; needs a release build
	uv run --group bench pytest benchmarks/ --codspeed -n 0 -p no:randomly --no-cov

.PHONY: bench-rust
bench-rust:  ## Criterion: catalog load, analyzer, check/rewrite_source, one query; extra args via ARGS=
	cargo bench --manifest-path rust/Cargo.toml -p sqlty-bench -- $(ARGS)

# --- Docs ---

.PHONY: docs
docs: playground  ## Build the docs site, strict via zensical.toml (output: site/)
	$(ZENSICAL) build --clean
	python3 scripts/playground_links.py site
	python3 scripts/structured_data.py site
	python3 scripts/offline.py site

.PHONY: wasm
wasm:  ## The engine as WebAssembly, in the @sqlty/wasm package (needs the wasm32-unknown-unknown target)
	cargo build --manifest-path rust/Cargo.toml --profile wasm --target wasm32-unknown-unknown -p sqlty-wasm
	cp rust/target/wasm32-unknown-unknown/wasm/sqlty_wasm.wasm npm/wasm/

.PHONY: playground
playground: wasm go-playground  ## The engine as WebAssembly, and Monaco and the fonts, for the docs playground
	cp npm/wasm/sqlty_wasm.wasm npm/wasm/engine.js npm/wasm/lsp.js npm/eslint-plugin/core.js docs/assets/playground/
	python3 scripts/generate_playground_examples.py
	python3 scripts/vendor_assets.py

.PHONY: check-playground
check-playground: docs  ## Load the built playground under /sqlty/ in Chromium (needs `playwright install chromium`)
	uvx --python 3.13 --with playwright==1.64.1 python scripts/check_playground.py --site site

.PHONY: lint-docs
lint-docs:  ## rumdl and Vale on the Markdown (the prek hooks)
	uv run prek run --all-files rumdl vale

.PHONY: generate-docs
generate-docs:  ## Regenerate the tables in docs/reference/{configuration,cli,rules}.md
	uv run python scripts/generate_docs.py

.PHONY: generate-stdlib-types
generate-stdlib-types:  ## Regenerate the standard-library class table
	uv run python scripts/generate_stdlib_types.py

.PHONY: generate-duckdb-rules
generate-duckdb-rules:  ## Regenerate the DuckDB function rules from DuckDB itself
	uv run python scripts/generate_duckdb_rules.py

.PHONY: docs-serve
docs-serve: playground  ## Serve the docs locally with live reload
	$(ZENSICAL) serve

# --- Go ---

GO_VET := $(CURDIR)/rust/target/go/sqlty-vet
GO_COVER := $(CURDIR)/rust/target/go/cover.out

.PHONY: go-lib
go-lib:  ## The sqlty executable that sqlty-vet asks, first on PATH for the Go targets
	cargo build --manifest-path rust/Cargo.toml --release -p sqlty-cli

go-test go-vet go-example go-lint go-fix: export PATH := $(CURDIR)/rust/target/release:$(PATH)

.PHONY: go-test
go-test: go-lib  ## The Go module's tests; fails on any statement they leave unrun
	mkdir -p $(dir $(GO_COVER))
	cd go/analyzer/testdata && go mod download
	cd go && go vet ./... && go test -count=1 -coverpkg=./... -coverprofile=$(GO_COVER) ./...
	cd go && go tool cover -func=$(GO_COVER) | awk '!/100.0%$$/ { short = 1; print } END { exit short }'

GO_PLAYGROUND_IMPORTS := context errors fmt strings time github.com/jackc/pgx/v5 github.com/jackc/pgx/v5/pgtype \
	github.com/jirikuncar/sqlty/go github.com/jirikuncar/sqlty/go/pgxq

.PHONY: go-playground
go-playground:  ## The Go analyzer as WebAssembly, and the export data of the packages queries.go may import, for the playground
	cd go/playground && go run export.go export $(GO_PLAYGROUND_IMPORTS)
	cd go && GOOS=js GOARCH=wasm go build -ldflags="-s -w" -o ../docs/assets/playground/sqlty_go.wasm ./playground
	mkdir -p docs/assets/vendor/go
	cp "$(shell go env GOROOT)/lib/wasm/wasm_exec.js" docs/assets/vendor/go/

.PHONY: go-vet
go-vet: go-lib  ## Build sqlty-vet and run it under go vet on go/example
	cd go && go build -o $(GO_VET) ./cmd/sqlty-vet
	cd go/example && go vet -vettool=$(GO_VET) ./...

.PHONY: go-example
go-example: go-vet  ## Vet, then build go/example (run it: cd go/example && DATABASE_URL=... ./app)
	cd go/example && go build -o app ./cmd/app

.PHONY: go-lint
go-lint: go-lib  ## Build a golangci-lint with the sqlty plugin and run it on go/example (needs golangci-lint v2)
	cd go/example && golangci-lint custom && $(CURDIR)/rust/target/go/golangci-sqlty run ./...

GO_FIX_TOOLCHAIN := go1.26.0

.PHONY: go-fix
go-fix: go-lint  ## Apply the analyzer's fixes with go vet -fix, go fix and golangci-lint --fix, and compare them with go/analyzer/testdata/fixes/*.golden
	cd go && GOTOOLCHAIN=$(GO_FIX_TOOLCHAIN) go build -o $(GO_VET)-fix ./cmd/sqlty-vet
	GOTOOLCHAIN=$(GO_FIX_TOOLCHAIN) scripts/check_go_fixes.sh $(GO_VET)-fix rust/target/go/golangci-sqlty

# --- Examples ---

.PHONY: check-examples
check-examples:  ## sqlty check on every example
	@echo "Running sqlty check on examples..."
	@for dir in $(EXAMPLE_DIRS); do \
		echo "  -> $$dir"; \
		uv run sqlty check $$dir/ || true; \
	done
	@echo "Done"

.PHONY: rewrite-examples
rewrite-examples:  ## sqlty rewrite on every example
	@echo "Running sqlty rewrite on examples..."
	@for dir in $(EXAMPLE_DIRS); do \
		echo "  -> $$dir"; \
		uv run sqlty rewrite $$dir/ || true; \
	done
	@echo "Done"

.PHONY: strip-examples
strip-examples:  ## sqlty strip on every example
	@echo "Running sqlty strip on examples..."
	@for dir in $(EXAMPLE_DIRS); do \
		echo "  -> $$dir"; \
		uv run sqlty strip $$dir/ || true; \
	done
	@echo "Done"
