#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf src/sqlty/.agents
mkdir -p src/sqlty/.agents
cp -R skills src/sqlty/.agents/skills
