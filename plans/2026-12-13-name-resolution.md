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

**Python.** One `Bindings` table per module, built in `ModuleFacts` from the parsed AST
(one walk, linear in statements): per scope (module, each function), name to its list of
bindings (`Import { module, name }`, `Other`). Class bodies are their own scope and do not
enclose methods. A name resolves to `sqlty.SQL` when every binding in its innermost binding
scope does. Imports from checked modules resolve through the project index's per-module
exports (`imports_of(entries, module)`, an `Arc` per module, already cached by content);
the index gains the module-level `Bindings` so a re-export follows the same rule,
memoized per `(module, name)` with a cycle guard. All four readers above ask the table; the
token reader (`import_lines::imports_of`) stays only for rewrite spelling. The lexer-only
paths (`Scan` without a parse) use the same table from the parse that `query_starts`
already does.

**TypeScript.** The ESLint rule reads syntax only (`r[hosts.minimal]`): for each tagged
template it sends the engine the tag's binding as the scope manager gives it:
`{ import: "postgres", member: "default" }`, `{ const: { calls: <binding> } }`,
`{ local: "function" | "class" | "object" }` or `unresolved`. The engine maps a package to a
driver (the `sqlty-drivers` TypeScript tables of the drivers stack, else a table in
`sqlty-wasm`) and decides read or not, so `tagged.rs` (server, `@sqlty/wasm`) shares the
decision: it scans `import` declarations and `const x = pkg(...)` of the buffer with the
same tokenizer it uses for tags.

**Go.** No code change; add `go/analyzer/testdata/names` (aliased import `sq`, dot import,
type alias `type Query = sqlty.SQL`, a local `SQL` type) so the behavior is pinned.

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

1. A tag the file cannot resolve (a parameter, an import from a project module): read with
   `driver` (as the delta says), or not read?
2. TypeScript driver packages: `postgres`, `pg`, `mysql2`, `better-sqlite3` now; add
   `slonik` and `@prisma/client` with the raw-query-tags work?
