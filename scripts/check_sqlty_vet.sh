#!/usr/bin/env bash
set -euo pipefail
vet=$(realpath "$1")
cd "$(dirname "$0")/../go"
minimum=go$(sed -n 's/^go //p' go.mod)
supported=$(curl -fsS 'https://go.dev/dl/?mode=json' | jq -r '.[].version')
cd example
for version in $minimum $supported; do
  export GOTOOLCHAIN=$version
  go mod download
  if ! out=$(go vet -vettool="$vet" ./... 2>&1) || [ -n "$out" ]; then
    echo "$out"
    echo "::error::sqlty-vet is not clean under $version"
    exit 1
  fi
  echo "$version: clean"
done
