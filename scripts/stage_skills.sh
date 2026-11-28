#!/usr/bin/env bash
# Copy skills/ into the package, where library-skills finds them (sqlty/.agents/skills/).
# Run before building a wheel or sdist; src/sqlty/.agents/ is gitignored.
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf src/sqlty/.agents
mkdir -p src/sqlty/.agents
cp -R skills src/sqlty/.agents/skills
