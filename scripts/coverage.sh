#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-nightly}
crates=$(ls rust/crates)
target=$PWD/rust/target
ci=$target/ci
archive=$ci/tests.tar.zst
reports=$target/test-reports
run=()

build() {
  (($#)) || set -- python $crates
  local tests=(--workspace)
  [[ $* != python ]] || tests=(-p sqlty-core)
  rm -rf "$ci" && mkdir -p "$ci"
  eval "$(cd rust && cargo llvm-cov show-env --sh)"
  (cd rust && cargo llvm-cov clean --workspace)
  if [[ " $* " == *" python "* ]]; then
    uv run --no-sync maturin pep517 build-wheel --editable --profile dev --compatibility off --out "$ci"
  fi
  (cd rust && uv run --no-sync cargo nextest archive "${tests[@]}" --cargo-profile dev --archive-file "$archive")
}

extract() {
  rm -rf "$reports" && mkdir -p "$reports"
  (cd rust && cargo nextest run --archive-file "$archive" --extract-to . --extract-overwrite -E 'none()' --no-tests=pass)
}

gate() {
  local others missed floor
  others=$(grep -vx "$1" <<<"$crates" | paste -sd'|')
  missed=$(
    (cd rust && cargo llvm-cov report --nextest-archive-file "$archive" --show-missing-lines --ignore-filename-regex "crates/($others)/|^$target/") |
      tee /dev/stderr |
      awk '/^Uncovered Lines:/ { listed = 1; next } listed && /: / {
        sub(/^[^:]*: /, "")
        for (i = split($0, ranges, ", "); i; i--) n += split(ranges[i], r, "-") > 1 ? r[2] - r[1] + 1 : 1
      } END { print n + 0 }'
  )
  floor=$(awk -v crate="$1" '$1 == crate { print $2 }' scripts/coverage-floors.txt)
  floor=${floor:-0}
  if ((missed > floor)); then
    echo "::error::$1: $missed lines never run, over its floor of $floor (scripts/coverage-floors.txt)"
    return 1
  elif ((missed < floor)); then
    echo "::warning::$1: $missed lines never run: lower its floor of $floor in scripts/coverage-floors.txt"
  fi
}

nextest() {
  local package
  package=$(sed -n 's/^name = "\(.*\)"/\1/p;T;q' "rust/crates/$1/Cargo.toml")
  (cd rust && "${run[@]}" cargo nextest run --binaries-metadata "$target/nextest/binaries-metadata.json" \
    --cargo-metadata "$target/nextest/cargo-metadata.json" --target-dir-remap "$CARGO_LLVM_COV_TARGET_DIR/target" \
    --tool-config-file "coverage:$CARGO_LLVM_COV_TARGET_DIR/nextest.toml" \
    -E "package($package)")
  cp "$CARGO_LLVM_COV_TARGET_DIR/nextest/default/junit.xml" "$reports/$2.xml"
}

isolate() {
  export CARGO_LLVM_COV_TARGET_DIR=$target/cov/$1 LLVM_PROFILE_FILE=$target/cov/$1/rust-%p-%4m.profraw
  rm -rf "$CARGO_LLVM_COV_TARGET_DIR" && mkdir -p "$CARGO_LLVM_COV_TARGET_DIR/target"
  ln -s "$target/debug" "$CARGO_LLVM_COV_TARGET_DIR/target/debug"
  printf '[store]\ndir = "%s"\n' "$CARGO_LLVM_COV_TARGET_DIR/nextest" >"$CARGO_LLVM_COV_TARGET_DIR/nextest.toml"
}

python_package() {
  isolate python
  run=(uv run --no-sync)
  export COVERAGE_FILE=$PWD/.coverage
  uv pip install --no-deps "$ci"/sqlty-*.whl
  [[ -e $target/debug/lib_core.so ]] || install -m 755 src/sqlty/_core.*.so "$target/debug/lib_core.so"
  uv run --no-sync coverage erase
  local pytest=(uv run --no-sync pytest --cov --cov-append --cov-fail-under=0)
  "${pytest[@]}" -m "not timing and not pg" --junit-xml="$reports/python.xml"
  if [[ -n ${SQLTY_PG_DSN:-} ]]; then
    "${pytest[@]}" -m pg -n 0 --junit-xml="$reports/python-pg.xml"
  fi
  "${pytest[@]}" -m timing -n 0 -p no:randomly --junit-xml="$reports/python-timing.xml"
  nextest sqlty-ext python-core
  uv run --no-sync coverage report
  gate sqlty-ext
}

crate() {
  isolate "$1"
  nextest "$1" "$1"
  gate "$1"
}

case ${1:-} in
build) shift && build "$@" ;;
extract) extract ;;
summary) python3 scripts/slowest.py "$reports" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}" ;;
*)
  trap '[[ -z ${running:-} ]] || echo "$running $((SECONDS - start))" >>"$reports/times.txt"' EXIT
  (($#)) || set -- python $(grep -vx sqlty-ext <<<"$crates")
  for package; do
    running=$package start=$SECONDS
    if [[ $package == python ]]; then python_package; else crate "$package"; fi
    echo "$package $((SECONDS - start))" >>"$reports/times.txt"
    running=
  done
  ;;
esac
