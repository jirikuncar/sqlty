#!/usr/bin/env bash
set -euo pipefail
target=$1
out=$(realpath -m "$2")
cd "$(dirname "$0")/.."
cargo build --locked --profile dist -p sqlty-ffi --target "$target" --manifest-path rust/Cargo.toml
mkdir -p rust/target/release
cp "rust/target/$target/dist/libsqlty_ffi.a" rust/target/release/libsqlty_ffi.a
cd go && CGO_ENABLED=1 go build -trimpath -ldflags "-s -w" -o "$out" ./cmd/sqlty-vet
