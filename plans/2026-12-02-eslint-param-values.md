# ESLint plugin: check interpolated values against parameter types (#1759)

> **Status:** in review: engine `values`, plugin members, real-server test for both drivers, docs.

## Split

- The plugin (`npm/eslint-plugin/index.js`) reads each `${...}` type with the TypeScript
  checker, only when `parserServices.program` exists, and turns each union member into what
  the driver sends (`values.js`):
  - `{ text }` for what the server reads as text: a string, number or bigint literal, a
    boolean (node-postgres sends `true` as `'true'`), a `Date` on node-postgres.
  - `{ typed, text? }` for what postgres.js sends with a type: `bool`, `timestamptz`
    (a `Date`), `int8` (a bigint).
  - `{ null: true }` for `null`, and `undefined` on node-postgres.
  - `undefined` (unknown) for `any`, `unknown`, a wide `string` or `number`, objects,
    arrays and `Buffer`: the value is not judged.
  - `undefined` on postgres.js is reported by the plugin: the driver throws.
- The engine (`query` op, `values` per placeholder) judges each member against the
  parameter: not nullable, not valid text for its type, an enum or `CHECK` value, invalid
  JSON for `json`/`jsonb`, text that is no array literal, a typed value the server cannot
  assign. It answers `param-type-mismatch` diagnostics with the placeholder's `param`.
- A `const` bound to a literal is read as that literal, as the Python rule does.

## Steps

1. Engine: `values` in the `query` request, `rejected_param` in `sqlty-python::input`.
   Check: `rust/crates/sqlty-wasm/tests/query.rs`.
2. Plugin: type information, members, messages at the interpolation.
   Check: plugin tests with a `tsconfig.json` fixture and `projectService`.
3. Real server: `npm/eslint-plugin/drivers/drivers.test.js`, every case through `pg` and
   `postgres` against PostgreSQL, the plugin's verdict equal to the server's.
   Check: a CI job with a PostgreSQL service.
4. Docs: the recipe and the README say how to turn type information on.
