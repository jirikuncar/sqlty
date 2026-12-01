#!/usr/bin/env bash
set -euo pipefail
vet=$(realpath "$1")
golangci=$(realpath "$2")
root=$(realpath "$(dirname "$0")/..")
failed=0

fixed() {
	local name=$1
	shift
	local dir
	dir=$(mktemp -d)
	cp -r "$root/go/analyzer/testdata/." "$dir"
	cp "$root/go/example/.golangci.yml" "$dir"
	(cd "$dir" && go mod edit -replace "github.com/jirikuncar/sqlty/go=$root/go")
	for run in first second; do
		(cd "$dir" && { "$@" ./fixes/... > "$dir/out.txt" 2>&1 || true; })
		for golden in "$dir"/fixes/*.golden "$dir"/fixes/*/*.golden; do
			if ! diff -u "$golden" "${golden%.golden}"; then
				echo "$name, $run run: ${golden%.golden} is not its golden file"
				cat "$dir/out.txt"
				failed=1
			fi
		done
		if ! (cd "$dir" && go build ./fixes/...); then
			echo "$name, $run run: the fixed code does not build"
			failed=1
		fi
	done
	rm -rf "$dir"
}

fixed "go vet -fix" go vet -vettool="$vet" -fix
fixed "go fix" go fix -fixtool="$vet"
GOLANGCI_LINT_CACHE=$(mktemp -d) fixed "golangci-lint run --fix" "$golangci" run --fix
exit $failed
