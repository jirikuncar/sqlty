# Resolve names as each language does

Requirements: `r[hosts.names]` (new), `r[hosts.python.names]` (new),
`r[hosts.typescript.tags]` (new), `r[hosts.go.names]` (new); changed
`r[hosts.python.marker.wrapper]`, `r[hosts.typescript.types]`. Read:
`r[hosts.python.marker.helpers]`, `r[hosts.python.marker.drivers]`,
`r[hosts.typescript.eslint]`, `r[hosts.minimal]`, `r[hosts.parity]`, `r[perf.linear]`.
Audit: project files `import-resolution/audit.md`.

## Today

| Host | Reader | Resolution |
|------|--------|------------|
| Python | unmarked `SQL[...]` (`import_lines::imports_of`, tokens) | module-level lines, any binding wins |
| Python | `Annotated[str, SQL]` helpers (`helper_defs::marker_names`) | AST imports at any depth, no `*`, no `import sqlty.x`, scope ignored |
| Python | row classes (`row_types::imports`) | module level, later binding wins |
| Python | driver literal (`drivers::literal`) | the text `SQL` / `sqlty.SQL` |
| TypeScript | ESLint `targets`, engine `tagged.rs` | tag text only; driver from one option |
| Go | `sqlty-vet` | `go/types`, package path (correct) |

## Design

**Python.** Extend what exists rather than add a third walk: `scopes.rs` already records
module, function and class scopes in pre-order, and `imports.rs::Imports` every import at
any depth. One pass over the parsed module fills, per block, name to its bindings:
`Sqlty(object)`, `Driver(object)`, `Helper` (a `def` with an `SQL[...]`-annotated
parameter, or a `[[functions]]` entry), `Import { module, name, level }`, `Other`.
Lookup follows `r[hosts.python.names]`; an `Import` from a checked module is resolved
through the project index (`HelperIndex::module`, its exports already cached per module by
content), memoized per `(module, name)` with a cycle guard. The unmarked wrapper
(`Scan`/`wrapper_calls`), `helper_defs::marker_names` and `drivers::literal` ask it.
`import_lines::imports_of` stays for rewrite spelling and for modules that do not parse.
Row types (`row_types::imports`) stay under `r[hosts.python.types.static]`.

**TypeScript: which resolver (question 1).**

- A. One resolver in Rust over a real parse (`oxc_parser` + `oxc_semantic` 0.157, MIT): the
  ESLint rule sends the source and the tag positions, the engine resolves and decides, and
  `sqlty server` / `@sqlty/wasm` call the same code. Scoping lives in one place
  (adr/0024). Cost: a new dependency and wasm size (to measure), a second parse of the file
  in ESLint.
- B. ESLint resolves with its scope manager and sends the engine the binding it found
  (`{ import: "postgres" }`, `{ local: "function" }`, `unresolved`); the engine maps
  packages to drivers. `tagged.rs` (server, wasm) has no scopes, so it resolves only
  module-level imports and declarations: a parameter shadowing a module-level `sql` is read
  by ESLint with `driver` and by the server as postgres.js, which `r[hosts.typescript.tags]`
  forbids unless the requirement narrows to module level.

The package-to-driver table lives in the crate `tagged.rs` lives in (`sqlty-python`), or in
`sqlty-drivers` once the drivers stack merges.

**Go.** No code change; add `go/analyzer/testdata/names`: an aliased import `sq`, a dot
import, `type Q[R, P any] = sqlty.SQL[R, P]` (read) and `type D[R, P any] sqlty.SQL[R, P]`
(not read), a local type named `SQL` (not read).

## Tests (written with the code; the delta cites none yet)

`tests/mdtest/check/name_resolution.md`:

```python
# scope: only f's query is read
def f():
    from sqlty import SQL
    # error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
    return SQL[tuple[str]]("SELECT id FROM users")

def g(SQL):
    return SQL[tuple[str]]("SELECT id FROM users")

class C:
    from sqlty import SQL
    def m(self):
        return SQL[tuple[str]]("SELECT id FROM users")
```

```python
# every binding must be SQLTy's
try:
    from sqlty import SQL
except ImportError:
    SQL = str
q = SQL[tuple[str]]("SELECT id FROM users")
```

```python
# re-export through a checked module (app/db.py: `from sqlty import SQL`)
from app.db import SQL
# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[int]]"
q = SQL[tuple[str]]("SELECT id FROM users")
```

```python
# the same rule for helpers
from typing import Annotated
from sqlty import *
def run(query: Annotated[str, SQL]) -> None: ...
# error: [unknown-column]
run("SELECT nope FROM users")
```

TypeScript, in `npm/eslint-plugin/test/check-sql.test.js` and an engine test in
`rust/crates/sqlty-wasm/tests/template.rs`:

```ts
import postgres from "postgres";
import { sql as other } from "not-a-driver";
const sql = postgres();
sql<{ id: number }[]>`SELECT id FROM users`;          // postgres.js types
const local = { sql: (s: TemplateStringsArray) => s };
local.sql`SELECT nope FROM users`;                     // not read
function f(sql: unknown) { sql`SELECT nope FROM users`; } // read with `driver`
```

## Cost

One AST walk per module that the check already parses; the index already stores per-module
exports. Measure with `make bench-ab` (Python per file, p10k/p50k) and the ESLint benchmark;
expect noise.

## Out of scope

Flow-sensitive narrowing (`if` branches binding different values are both bindings), stub
files (`.pyi`), `importlib`, `__getattr__` modules, TypeScript type-only resolution through
the type checker.

## Questions

1. TypeScript resolver: A (one Rust resolver over a real parse, recommended) or B (ESLint
   scopes, module-level only in the engine)?
2. A tag whose driver belongs to another dialect than the configured one (`mysql2` in a
   postgres project): reported as a configuration error at the tag, or checked with
   `driver`?
3. TypeScript driver packages: add `slonik` and `@prisma/client` with the raw-query-tags
   work?
