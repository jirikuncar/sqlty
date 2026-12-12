# 0019. Playground architecture

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

The playground runs SQLTy compiled to WebAssembly in the browser, inside the docs site. A Rust panic poisons the instance. The main thread cannot instantiate a large module synchronously. Its logic must also run in Node for tests and evals, and most visitors use a small part of it.

## Decisions

- A Rust panic traps and poisons the WebAssembly instance, so `engine.js` keeps a pre-instantiated spare that re-answers the failed request (reported as `internal-error`). The spare is made in advance because the browser main thread instantiates a module this large only asynchronously; synchronous instantiation is used only where the host allows it (Node.js, the VS Code extension host). [npm/wasm/engine.js:1](https://github.com/jirikuncar/sqlty/blob/92f4106/npm/wasm/engine.js#L1)
- After an `internal-error`, the playground does not run the breaking comparison, because the crashed check would crash again on the spare engine instance. [docs/assets/playground/playground.js:566](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L566)
- `ask.js`, `share.js` and `steps.js` are kept free of DOM access, so that `scripts/ask_eval` and `tests/playground.test.mjs` can run them outside the browser. [docs/assets/playground/ask.js:1](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/ask.js#L1), [docs/assets/playground/share.js:1](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/share.js#L1), [docs/assets/playground/steps.js:1](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/steps.js#L1)
- The tagged-template checking shared by the ESLint rule and the docs playground lives in `core.js` and imports neither ESLint nor Node.js modules, so the same code runs in the browser playground. [npm/eslint-plugin/core.js:1](https://github.com/jirikuncar/sqlty/blob/92f4106/npm/eslint-plugin/core.js#L1)
- Monaco's TypeScript language service is disabled at start and only enabled by `speak()` once `queries.ts` is shown, so Python sessions never pay for it. [docs/assets/playground/playground.js:107](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L107)
- The list of releases is fetched from npm only when the version select is first opened, because most sessions never ask for one. [docs/assets/playground/playground.js:847](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L847)
- Share links are capped at 8000 characters, because most browsers and chat apps keep links up to that length. Larger sessions are not put in the URL. [docs/assets/playground/share.js:4](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/share.js#L4)
- The playground's Command Palette and context menu name SQLTy commands exactly as the VS Code extension does. [docs/assets/playground/playground.js:814](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L814)

## Consequences

Logic that tests or evals need goes in a DOM-free module. A new request type handles `internal-error` and the spare instance. Anything loaded at start is paid for by every visitor; measure it.
