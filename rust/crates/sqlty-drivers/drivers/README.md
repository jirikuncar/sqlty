# Driver definitions

What SQLTy knows about a database driver is declared here, one file per driver, instead of
in the code of the engine and the hosts. `build.rs` compiles the files into static tables
(`$OUT_DIR/drivers.rs`), so nothing is read or parsed at run time
([spec](../../../../spec/hosts/README.md#drivers), [plan](../../../../plans/2026-12-12-driver-files.md)).

```toml
# drivers/python/asyncpg.driver.toml
[driver]
id = "python.asyncpg"
language = "python"
package = "asyncpg"
dialects = ["postgres"]
reference = "asyncpg documentation, asyncpg Usage, Type Conversion"
docs = "https://magicstack.github.io/asyncpg/current/usage.html#type-conversion"
versions = ">=0.25"
reasoning = "asyncpg decodes and encodes values with its own codecs."

[[values]]
id = "python.asyncpg.text-json"
reference = "asyncpg documentation, Type Conversion: json, jsonb as str"
docs = "https://magicstack.github.io/asyncpg/current/usage.html#type-conversion"
versions = ">=0.25"
reasoning = "asyncpg returns json and jsonb as their text unless the connection sets a codec."

[values.reads]
JSON = "str"
JSONB = "str"
```

## Format

| Table | Key | Meaning |
|-------|-----|---------|
| `[driver]` | `id` | `<language>.<file name>` |
| | `language` | `python`, `go` or `typescript`, the directory it is in |
| | `package` | The package users import |
| | `dialects` | The dialects it connects to, as `dialect` names them |
| | `placeholders` | Dialect (or `default`) to `native`, `percent` (`%s`, `%(name)s`) or `percent-or-native`; `native` when absent |
| | `behaviours` | What it does that a table cannot say (below) |
| | `via` | Methods of a receiver that return another one (`cursor`, `acquire`) |
| | `rows`, `typed-rows` | What its own calls return rows as, and what runs a query into typed rows instead, in messages |
| | `options`, `rewriters`, `mappers` | Go: qualified type patterns (`pkg.Name`, `pkg.Prefix*`, `pkg.*`) of arguments that configure the query rather than bind a parameter, that rewrite its placeholders, and names whose use changes how it names struct fields |
| | `nullable`, `null-wrappers` | Go: qualified type patterns that hold NULL themselves, or in a struct whose first field holds the value |
| `[[receivers]]` | `classes` | Qualified classes of its connections and cursors; calling one makes one |
| | `constructors` | Qualified functions that return one |
| | `objects` | Qualified module-level ones, or mappings of them (`django.db.connections`) |
| `[[calls]]` | `methods` or `functions` | Method names, or qualified function names, that run a query |
| | `on` | What the methods are called on: `receiver` (default), `any` name when `wraps` decides, or `.<attribute>` of any value |
| | `query` | The position of the query argument, 0 by default |
| | `params` | `argument` (one sequence or mapping), `mapping` (one dict literal or none), `rows` (one per execution), `variadic` (each argument one parameter), `variadic-rows` |
| | `keywords` | The keywords the parameters may be passed by |
| | `rows` | It returns rows the driver builds, not the query's row type |
| | `builds-rows` | It builds each row as the query's row type |
| | `reads` | The name it reads rows by, when the call itself reads them |
| | `wraps` | Qualified functions the query must be wrapped in |
| | `chained-reads` | `false` when rows read from its result are not checked |
| | `packages` | Go: the import paths its methods are in, the driver's `package` by default |
| | `type` | Go: methods of this named type only |
| | `dest`, `dest-names` | Go: it scans into the argument before the query, `one` row or a `slice`, naming struct fields `lower` or `snake` |
| | `behaviours` | As the driver's, for this call only |
| `[[values]]` | `id` | `<driver id>.<name>` |
| | `reads` | SQL type, as the analyzer spells it, to the host type the driver loads it as, in place of the reference driver's |
| `[[sends]]` | `id` | `<driver id>.<name>` |
| | `strict` | Host types the driver encodes a parameter as, refusing text for them; a name also covers its generics (`list` covers `list[int]`) |

Behaviours: `dialect-bound` (parameters checked only in its `dialects`), `lone-value` (a value
that is not a sequence or mapping binds one `%s`), `none-is-no-params` (`None` sends the query
unformatted), `text-is-sequence` (a `str` or `bytes` is a sequence of parameters),
`type-form` (an optional type form between the query and its parameters), `named-params`
(`:name` bound from a struct or map, `::` read as an escaped `:`), `prepares` (returns a
statement that runs the query later), `runs-prepared` (runs the query of its statement),
`untyped-parameters` (parameters are sent untyped, so PostgreSQL infers their type).

Every table carries its provenance: `reference` (the documentation or source and the
version it describes), `docs` (an `https://` link), `versions` (the driver versions it holds
for) and `reasoning` (one sentence). The build fails on a missing or empty one, an unknown
key, language or dialect, an id outside its driver, or an id used twice.

## Checks

- `tests/test_core_invariants.py::test_every_driver_entry_is_asserted`: each `[[values]]`
  entry has an mdtest that configures the driver and asserts one of its columns
  (`-- columns:`), each `[[sends]]` entry one whose `param-type-mismatch` names a strict type,
  and each `[[calls]]` entry a `# drivers:` assertion naming it.
- `scripts/check_driver_names.py` (prek `check-driver-names`): no engine or host source
  outside tests spells a qualified name a definition declares (`asyncpg.BitString`).
