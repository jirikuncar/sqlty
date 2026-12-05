#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-nightly}
crates=$(ls rust/crates)
reports=$PWD/rust/target/test-reports
rm -rf "$reports" && mkdir -p "$reports"
summary() {
  if [[ -n ${running:-} ]]; then echo "$running $((SECONDS - start))" >>"$reports/times.txt"; fi
  python3 scripts/slowest.py "$reports" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
}
trap summary EXIT
(($#)) || set -- python $(grep -vx sqlty-ext <<<"$crates")
runner=test tests=(test)
if cargo nextest --version >/dev/null 2>&1; then runner=nextest tests=(nextest run); fi
build_only=()
if [[ -n ${COVERAGE_BUILD_ONLY:-} && $runner == nextest ]]; then build_only=(-E 'none()' --no-tests=pass)
elif [[ -n ${COVERAGE_BUILD_ONLY:-} ]]; then build_only=(--no-run); fi

report() {
  if [[ $runner == nextest ]]; then cp rust/target/nextest/default/junit.xml "$reports/$1.xml"; fi
}

gate() {
  local others missed floor
  others=$(grep -vx "$1" <<<"$crates" | paste -sd'|')
  missed=$(
    (cd rust && cargo llvm-cov report --show-missing-lines --ignore-filename-regex "crates/($others)/") |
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

python_package() {
  export COVERAGE_FILE=$PWD/.coverage
  uv run --no-sync coverage erase
  (
    eval "$(cd rust && cargo llvm-cov show-env --sh)"
    (cd rust && cargo llvm-cov clean --workspace)
    uv run --no-sync maturin develop --manifest-path rust/crates/sqlty-ext/Cargo.toml
    if [[ -n ${COVERAGE_BUILD_ONLY:-} ]]; then
      (cd rust && uv run --no-sync cargo "${tests[@]}" -p sqlty-core "${build_only[@]}")
      return
    fi
    local pytest=(uv run --no-sync pytest --cov --cov-append --cov-fail-under=0)
    "${pytest[@]}" -m "not timing and not pg" --junit-xml="$reports/python.xml"
    if [[ -n ${SQLTY_PG_DSN:-} ]]; then
      "${pytest[@]}" -m pg -n 0 --junit-xml="$reports/python-pg.xml"
    fi
    "${pytest[@]}" -m timing -n 0 -p no:randomly --junit-xml="$reports/python-timing.xml"
    (cd rust && uv run --no-sync cargo "${tests[@]}" -p sqlty-core)
    report python-core
    uv run --no-sync coverage report
    gate sqlty-ext
  )
}

package_name() {
  sed -n 's/^name = "\(.*\)"/\1/p;T;q' "rust/crates/$1/Cargo.toml"
}

selected=()
for package; do
  [[ $package == python ]] || selected+=(-p "$(package_name "$package")")
done

crate() {
  [[ -z ${COVERAGE_BUILD_ONLY:-} ]] || return 0
  local package select
  package=$(package_name "$1")
  select=(-p "$package")
  if [[ $runner == nextest ]]; then select=("${selected[@]}" -E "package($package)"); fi
  (cd rust && cargo llvm-cov clean --profraw-only && cargo llvm-cov $runner --no-report "${select[@]}")
  report "$1"
  gate "$1"
}

if [[ -n ${COVERAGE_BUILD_ONLY:-} && ${#selected[@]} -gt 0 ]]; then
  (cd rust && cargo llvm-cov $runner --no-report "${selected[@]}" "${build_only[@]}")
fi

for package; do
  running=$package start=$SECONDS
  if [[ $package == python ]]; then python_package; else crate "$package"; fi
  echo "$package $((SECONDS - start))" >>"$reports/times.txt"
  running=
done
