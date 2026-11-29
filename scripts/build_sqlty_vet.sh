#!/usr/bin/env bash
# sqlty-vet for a Rust target, with the engine linked in:
#
#   scripts/build_sqlty_vet.sh x86_64-unknown-linux-gnu dist/bin/x86_64-unknown-linux-musl/sqlty-vet
#
# cgo links the C library of the build machine: a glibc target, built on the oldest runner.
# go/engine links rust/target/release/libsqlty_ffi.a, which this replaces with the target's.
set -euo pipefail
target=$1
out=$(realpath -m "$2")
cd "$(dirname "$0")/.."
cargo build --locked --profile dist -p sqlty-ffi --target "$target" --manifest-path rust/Cargo.toml
mkdir -p rust/target/release
cp "rust/target/$target/dist/libsqlty_ffi.a" rust/target/release/libsqlty_ffi.a
cd go && CGO_ENABLED=1 go build -trimpath -ldflags "-s -w" -o "$out" ./cmd/sqlty-vet
