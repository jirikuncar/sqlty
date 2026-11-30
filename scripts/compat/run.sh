#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
sources=("$@")
if [ ${#sources[@]} -eq 0 ]; then
    sources=(sqlalchemy drivers sqlglot django tortoise sqlmodel piccolo ormar peewee pony sqlobject)
fi
requirements=$(mktemp)
trap 'rm -f "$requirements"' EXIT
for source in "${sources[@]}"; do
    uv export --project scripts/compat --only-group "$source" --no-hashes --frozen --no-emit-project \
        --quiet > "$requirements"
    echo "== $source"
    uv run --no-sync --with-requirements "$requirements" python scripts/compat/run.py "$source"
done
