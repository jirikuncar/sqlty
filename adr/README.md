# Architecture decision records

These records hold the decisions the code cannot show: why a limit has its value, why a simpler approach was rejected, what an invariant protects. Code comments are banned by `scripts/check_comments.py`, so a decision goes here and nothing in the code links to it. Each record links to the code it governs at the commit it was recorded from. To add one, take the next number, name the file `NNNN-kebab-title.md`, and follow the format of the others: a title, a status line, then `Context`, `Decisions` (one bullet per decision, its reason, and a link to the code) and `Consequences`. Add a row to the table below.

| Number | Title | Summary |
| --- | --- | --- |
| [0001](0001-checking-never-runs-user-code.md) | Checking never runs user code | sqlty reads source and configuration statically; it never imports, executes or evaluates what it checks. |
| [0002](0002-schema-loading-stays-linear.md) | Schema loading stays linear | The schema loader changes tables in place, retries stuck statements in bulk and caps its work, so a short schema cannot take minutes. |
| [0003](0003-bounded-analysis-of-hostile-input.md) | Bounded analysis of hostile input | Analysis caps columns, parameters and join width at database limits, and every scan stays linear. |
| [0004](0004-stack-depth-and-segments.md) | Stack depth and stack segments | Deep recursion runs on large thread stacks and grows by `stacker` segments; unbounded chains are walked without recursion. |
| [0005](0005-analyze-each-query-once.md) | Analyze each query once | Parses and analyses are cached by query text, subquery and SELECT address, and checks share them. |
| [0006](0006-copy-on-write-analyzer-state.md) | Copy-on-write analyzer state | Analyzer scopes and facts share their lists behind reference counts and copy only on a real change. |
| [0007](0007-memory-footprint.md) | Memory footprint | mimalloc on Linux, rare fields behind pointers, sorted slices for frozen maps, and no teardown at exit. |
| [0008](0008-threads-locks-and-shared-caches.md) | Threads, locks and shared caches | Schema loads never hold a lock while waiting on the pool; process caches parse outside the lock and stay order-independent. |
| [0009](0009-python-source-matches-cpython.md) | Python source handling matches CPython | The Rust parser, tokenizer, unparser and rewriter answer only where they read and print Python exactly as CPython does. |
| [0010](0010-dialect-semantics-in-sql-typing.md) | Dialect semantics in SQL typing | Operator precedence, subscripts, `CASE`, star expansion and type categories follow each database's documented behaviour. |
| [0011](0011-nullability-and-narrowing.md) | Nullability and narrowing | Nullability is keyed by resolved column identity, placeholders prove nothing, and null-write checks run only where they are sound. |
| [0012](0012-python-types-follow-the-drivers.md) | Python types follow the drivers | A result's Python type is what the default driver returns with default settings; parameter types follow what the driver sends. |
| [0013](0013-real-databases-and-libraries-as-oracles.md) | Real databases and libraries as oracles | Typing and input checks are verified against live servers, drivers and CPython, not against sqlty's own expectations. |
| [0014](0014-diagnostics-rules-and-fixes.md) | Diagnostics, rules and fixes | Severities, defaults and suggestions avoid false positives and guesses; every fix stands alone. |
| [0015](0015-performance-budgets-and-measurement.md) | Performance budgets and measurement | Checks are budgeted against a database round trip, measured on CPU time or repeated runs, and scaling is tested by ratio. |
| [0016](0016-test-harness-design.md) | Test harness design | mdtest, Hypothesis and proptest are set up so that results, coverage and line numbers do not depend on the run. |
| [0017](0017-project-layout-and-breaking-check.md) | Project layout and the breaking check | Settings routing, `site-packages` discovery and the breaking check's worktree and snapshots resolve files as the real checkout does. |
| [0018](0018-language-server-and-vs-code-extension.md) | Language server and VS Code extension | The server tolerates real clients' quirks, keeps its token legend stable, and the extension pins a minimum server version. |
| [0019](0019-playground-architecture.md) | Playground architecture | The docs playground runs the WebAssembly engine with a spare instance, keeps logic DOM-free and loads heavy parts on demand. |
| [0020](0020-playground-browser-behaviour.md) | Playground browser behaviour and its tests | Presentation mode, keyboard handling and popovers work around browser limits; browser tests stub the network and avoid flakes. |
| [0021](0021-natural-language-queries.md) | Natural-language queries in the playground | The playground's ask feature uses Qwen2.5 Coder models and prompts chosen by `scripts/ask_eval`. |
| [0022](0022-packaging-release-and-python-api.md) | Packaging, release and the Python API | Package names, build tool versions, release checks and the public Python surface are fixed by what registries and type checkers require. |
| [0023](0023-explicit-any.md) | Explicit `Any` only where nothing else types it | Type-checked Python and TypeScript spell `Any`/`any` only at the listed sites, each with its reason. |
| [0024](0024-host-code-stays-minimal.md) | Language-specific code stays minimal | Logic lives in the Rust engine; Go and TypeScript keep only what reads their syntax and types and calls the engine. |
| [0025](0025-python-3-12-and-newer.md) | Python 3.12 and newer | The package and `python-version` support CPython 3.12 to 3.15, the versions the documented typing is written in; newer-only features are rows of a version table. |
| [0026](0026-pure-python-package.md) | Pure Python package, native CLI in `sqlty-cli` | `sqlty` is a pure wheel that requires `sqlty-cli`, the native executable as one wheel per platform; `sqlty.core` is removed. |
