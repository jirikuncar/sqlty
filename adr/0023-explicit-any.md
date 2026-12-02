# 0023. Explicit `Any` only where nothing else types it

Status: Accepted (recorded 2026-12-02)

## Context

`typing.Any` and TypeScript's `any` turn checking off in both directions: a value typed `Any` fits every parameter and every use of it passes. In code a type checker reads, each one hides a mismatch the checker would otherwise report. Removing them from `sqlty.drivers` showed that the helpers handed `SQL[T]` (a `str`, not a `LiteralString`) to psycopg's `execute`, built named-tuple rows through an untyped call, and returned an unchecked `import-style` value as `str`.

## Decisions

- Code a type checker reads (`src/`, `examples/`, `editors/vscode/src/`, the npm `.d.ts` files) spells `Any` or `any` only at a site listed below, with its reason. A value of any type is `object` or `unknown`; what is called is a `Protocol` or the library's own type; what flows through is a type parameter; where a runtime value meets its static type, such as a row built from `row_form`, a `cast` names the target type. `tests/test_explicit_any.py` fails on an unlisted site and on a row whose site is gone.
- `tests/`, `scripts/` and `benchmarks/` are not type-checked, so an annotation there checks nothing either way; they are outside the gate.
- Declarations that mirror a third-party library keep its `any`: the playground's `postgres` and `pg` stubs type an untyped row as `Record<string, any>`, as postgres.js (`Row`) and `@types/pg` (`QueryResultRow`) do, so the playground infers what a real project does. [docs/assets/playground/playground.js:105](https://github.com/jirikuncar/sqlty/blob/940a570/docs/assets/playground/playground.js#L105)

| Site | Why |
| --- | --- |
| `src/sqlty/__init__.py` `P_contra` | `SQL[R]` must accept a query whose parameters are typed. `P` is contravariant, so with an `object` default `SQL[R, tuple[int]]` would not fit `SQL[R]`; only the gradual `Any` keeps every `SQL[R]` annotation written before parameter types working. [src/sqlty/\_\_init\_\_.py:30](https://github.com/jirikuncar/sqlty/blob/940a570/src/sqlty/__init__.py#L30) |
| `src/sqlty/__init__.py` `Bound.params` | `Bound` is generic in its rows only, so `bind` erases `P`. `cursor.execute(*bound)` must still check against each driver's own parameter type (psycopg's and rustmy's `Params`, asyncpg's argument tuple), which only `Any` fits until `Bound` carries `P`. [src/sqlty/\_\_init\_\_.py:67](https://github.com/jirikuncar/sqlty/blob/940a570/src/sqlty/__init__.py#L67) |
| `editors/vscode/src/test/unit/vscode.ts` `providers` | The unit tests swap `vscode` for this fake. The providers it collects are the extension's, typed against `@types/vscode`, while the tests call them with the fake's documents and positions and read the fake's results; typed as vscode's provider interfaces, their 12 calls report 28 type errors. [editors/vscode/src/test/unit/vscode.ts:267](https://github.com/jirikuncar/sqlty/blob/940a570/editors/vscode/src/test/unit/vscode.ts#L267) |

## Consequences

A new `Any` needs a row here, so review sees the reason next to the decision. Giving `Bound` its parameter type removes the `Bound.params` row. `cast` is not gated: each one names the type it asserts, and review checks that a real type could not replace it.
