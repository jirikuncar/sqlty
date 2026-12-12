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
| `[[values]]` | `id` | `<driver id>.<name>` |
| | `reads` | SQL type, as the analyzer spells it, to the host type the driver loads it as, in place of the reference driver's |
| `[[sends]]` | `id` | `<driver id>.<name>` |
| | `strict` | Host types the driver encodes a parameter as, refusing text for them; a name also covers its generics (`list` covers `list[int]`) |

Every table carries its provenance: `reference` (the documentation or source and the
version it describes), `docs` (an `https://` link), `versions` (the driver versions it holds
for) and `reasoning` (one sentence). The build fails on a missing or empty one, an unknown
key, language or dialect, an id outside its driver, or an id used twice.

## Checks

- `tests/test_core_invariants.py::test_every_driver_entry_is_asserted`: each `[[values]]`
  entry has an mdtest that configures the driver and asserts one of its columns
  (`-- columns:`), each `[[sends]]` entry one whose `param-type-mismatch` names a strict type.
- `scripts/check_driver_names.py` (prek `check-driver-names`): no engine or host source
  outside tests spells a qualified name a definition declares (`asyncpg.BitString`).
