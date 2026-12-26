# Driver definitions

What SQLTy knows about a database driver is declared here, one file per driver, instead of
in the code of the engine and the hosts. `build.rs` compiles the files into static tables
(`$OUT_DIR/drivers.rs`), so nothing is read or parsed at run time
([spec](../../../../spec/hosts/README.md#drivers)).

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
| | `default` | The driver whose values its dialects get when none is configured; a dialect no driver serves gets PostgreSQL's |
| | `title` | What messages call it, its `package` by default |
| | `placeholders` | Dialect (or `default`) to `native`, `percent` (`%s`, `%(name)s`) or `percent-or-native`; `native` when absent |
| | `behaviours` | What it does that a table cannot say (below) |
| | `via` | Methods of a receiver that return another one (`cursor`, `acquire`) |
| | `rows`, `typed-rows` | What its own calls return rows as, and what runs a query into typed rows instead, in messages |
| | `composes` | Python: the module whose classes compose a query from parts (`psycopg.sql`), rendered as the driver renders them, with its template format specs (`:i`, `:l`, `:q`); one driver per language |
| | `options`, `rewriters`, `mappers` | Go: qualified type patterns (`pkg.Name`, `pkg.Prefix*`, `pkg.*`) of arguments that configure the query rather than bind a parameter, that rewrite its placeholders, and names whose use changes how it names struct fields |
| | `namers` | Go: qualified functions that name parameters: of a struct's fields (one argument) or a name and a value (two) |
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
| | `reads` | SQL type, as the analyzer spells it, or a kind of type (`int32`, `uint8`, `float64`, `decimal`, `text`, `bytes`, `json`, `date`, `time`, `timestamp`, ...) to the host type the driver loads it as, in place of the reference driver's; Go lists the types it scans into, the best first. A name wins over its kind |
| | `arrays` | TypeScript: the type of an array's element, where it differs from `reads` |
| | `binds` | Go: types a parameter also binds from |
| | `baseline` | How the dialect's reference (`default`) driver loads values where they differ from the dialect's own mapping, which every project of the dialect gets; other entries are what a `driver` setting adds |
| | `classes`, `otherwise` | TypeScript: the type by the storage class's Python type (`int`, `str`), for a driver that loads by what is stored, and the type when nothing matches |
| | `dialects` | The dialects the entry holds for, all of the driver's by default |
| | `computed` | SQL type or kind to the host type of a value MySQL computes, where it differs from `reads` |
| | `unreadable` | TypeScript: the SQL types, `ARRAY<...>` included, a query fails to return; an array of one is too |
| `[templates]` | `transform` | TypeScript: what the row type is wrapped in unless a target sets it (`{type}[]`) |
| | `fragments`, `interpolates` | Type names of interpolated SQL whose text is not known, and, where any other type is one, of the values |
| | `counts` | Methods of the tag's object that answer the number of rows: no row type, no column judged |
| | `helpers` | Objects whose calls and members are such SQL when type information is missing; `{tag}` is the tag's own |
| | `fragment-tags` | Methods of the tag's object that write a fragment, which is spliced in and never checked alone |
| | `tokens` | Type name to the SQL it is sent as, `{}` its placeholder |
| | `in-list` | What to write in place of a value after `IN`, and after `NOT IN` |
| | `declares`, `expressions` | The method called on a template whose object literal declares its columns, and the methods that make it an expression |
| | `codecs` | SQL type or kind to the codec to declare its column with |
| `[[codecs]]` | `names`, `decodes` | Codecs, and the SQL types and kinds they decode; a codec no entry names is not judged |
| `[[sends]]` | `id` | `<driver id>.<name>` |
| | `strict` | Host types the driver encodes a parameter as, refusing text for them; a name also covers its generics (`list` covers `list[int]`) |
| | `types` | Host types the driver sends with a SQL type of their own, whatever the query says, to that type |

Behaviours: `dialect-bound` (parameters checked only in its `dialects`), `lone-value` (a value
that is not a sequence or mapping binds one `%s`), `none-is-no-params` (`None` sends the query
unformatted), `text-is-sequence` (a `str` or `bytes` is a sequence of parameters),
`type-form` (an optional type form between the query and its parameters), `named-params`
(`:name` bound from a struct or map, `::` read as an escaped `:`), `prepares` (returns a
statement that runs the query later), `runs-prepared` (runs the query of its statement),
`untyped-parameters` (parameters are sent untyped, so PostgreSQL infers their type),
`json-codecs` (a connection may set its own JSON codec, so a `str` is a value to encode);
TypeScript: `list-helper` (a call of its tag with an array, after `IN`, is a list of its
elements), `sends-text` (parameters are checked as the text sent), `undefined-is-null`,
`serializes-json` (`JSON.stringify`, refusing a `bigint`), `serializes-booleans` (any value),
`serializes-dates` (a number is milliseconds), `dates-with-offset` (`+00:00`, not `Z`),
`unknown-arrays-as-text` (an array of an unloaded type is its text), `flat-arrays` (an array
of arrays is unreadable), `refuses-dates` (a `Date` throws), `sql-only` (the tag takes no row
type).

Every table carries its provenance: `reference` (the documentation or source and the
version it describes), `docs` (an `https://` link), `versions` (the driver versions it holds
for) and `reasoning` (one sentence). The build fails on a missing or empty one, an unknown
key, language or dialect, an id outside its driver, or an id used twice.

## Checks

- `tests/test_core_invariants.py::test_every_driver_entry_is_asserted`: each Python
  `[[values]]` entry has an mdtest that configures the driver and asserts one of its columns
  (`-- columns:`), each TypeScript and Go one, `[templates]` and
  `[[codecs]]` a `sqlty-wasm` test that names its id, each
  `[[sends]]` entry one whose `param-type-mismatch` names a strict type or that sends each of
  its `types` (`sent_param_types.md`), and each Python
  `[[calls]]` entry a `# drivers:` assertion naming it.
- `go/analyzer` `TestAnalyzer`: its test data runs each Go `[[calls]]` entry.
- `scripts/check_driver_names.py` (prek `check-driver-names`): no string in engine or host
  source outside tests spells a package or qualified name a definition declares
  (`asyncpg`, `asyncpg.BitString`); dialect names (`postgres`) are exempt.

## Contributing a driver

Driver maintainers add or correct support with a definition and its tests, without engine
code. Open an issue first only when the driver needs a behaviour the list above lacks.

1. **The file.** Copy the closest definition to
   `drivers/<language>/<package>.driver.toml`. Declare only where the driver differs from
   the reference driver of its dialect (`default = true`): the calls that run a query, the
   placeholders it binds and the types it loads and sends differently.
2. **Provenance.** Every table cites the documentation or source at the version it
   describes, with a link, the `versions` it holds for and one sentence of reasoning. A
   reviewer checks each entry against that link.
3. **Tests.** `test_every_driver_entry_is_asserted` fails until each entry is
   asserted:

   | Entry | Python | TypeScript | Go |
   |-------|--------|------------|----|
   | `[[calls]]` | a `# drivers: <line> <id>` line in `tests/mdtest/check/driver_entries.md` | | a call in `go/analyzer/testdata` that `TestAnalyzer` runs |
   | `[[values]]` | an mdtest under `tests/mdtest/<dialect>/` that sets `driver = "<package>"` and asserts a column (`-- columns:`) | a case naming the id in `sqlty-wasm/tests/query.rs` | as TypeScript |
   | `[[sends]]` | an mdtest whose `param-type-mismatch` names a strict type; an argument of each of `types` in `tests/mdtest/check/sent_param_types.md` | | |

   Each check has a case it reports and one it accepts, as everywhere in SQLTy.
4. **Run.**

   ```bash
   cargo test --manifest-path rust/Cargo.toml -p sqlty-drivers
   make test-mdtest
   uv run pytest tests/test_core_invariants.py tests/test_check_driver_names.py
   cd go/analyzer && go test ./...   # Go drivers
   uv run prek run --files rust/crates/sqlty-drivers/drivers/<language>/<package>.driver.toml
   ```

5. **Pull request.** Name the driver version you tested against; [CONTRIBUTING.md](../../../../CONTRIBUTING.md)
   covers the rest.
