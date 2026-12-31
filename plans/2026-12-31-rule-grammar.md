# Typing rules as one grammar

> **Status:** proposed; waits for approval of the requirements and the open questions.

Requirements: `r[sql.types.rule-signatures]`, `r[sql.types.rule-agreement]`,
`r[sql.types.rule-automata]`. They extend `r[sql.types.rules]`; `r[perf.sql]` and
`r[perf.linear]` stay as they are.

## Why

1,342 function rules and 173 operator rules already live outside the code. The rest does not:
about 240 decisions in 5,900 lines of Rust, counted by hand (±15%).

| What decides | Decisions | Lines | Goes into rules |
|--------------|-----------|-------|-----------------|
| Node, dialect and operand types | 108 | 2,540, of which 980 generated | yes |
| Also a word of the query (`EXTRACT` field, interval unit) | 33 | 520 | yes, as a table |
| A type built from another (array element, common type) | 52 | 990 | yes, naming a computed result |
| Scope, schema, narrowing facts, a subquery | 49 | 1,830 | no |

A rule is written up to four times (type, nullability, parameter, `--explain`), and the copies
disagree. Reproduced on main `c111b92`:

| Query | SQLTy | Should be |
|-------|-------|-----------|
| `CASE WHEN id > 1 THEN 'a' ELSE $1 END` | `Literal['a']` | `str`, as `COALESCE($1, 'a')` gives |
| DuckDB `SELECT MEAN(id) FROM t` | `float`: the NULL of an empty table is lost | nullable, as `AVG(id)` is |
| PostgreSQL `now() + $1` | parameter typed, result untyped | `TIMESTAMPTZ` |
| PostgreSQL `trim($1)`, `position('a' IN $1)` | parameter untyped | `TEXT`, as `btrim($1)` gives |
| PostgreSQL `timezone('UTC', dt)`, `dt` a `DATE` | untyped | `TIMESTAMP`, as `dt AT TIME ZONE 'UTC'` gives |

## The grammar

```toml
[[node]]
id = "postgres.node.at-time-zone"
dialects = ["postgres"]
signatures = [
    "AtTimeZone(TIMESTAMP, _: TEXT) -> TIMESTAMPTZ",
    "AtTimeZone(TIMESTAMPTZ | DATE | @untyped, _: TEXT) -> TIMESTAMP",
    "AtTimeZone(TIME | TIMETZ, _: TEXT) -> TIMETZ",
]
nullability = "operands"
```

`_` takes any operand; `: TEXT` is the type a placeholder there gets; `@untyped` is a string
literal or `NULL`; `...` repeats the last operand, and `any` asks for one of the repeated ones
only. References, versions and reasoning stay as today. This one rule replaces a `match` in
`expr.rs`, one in `nullability.rs` and one in `params.rs`.

A script wrote all 1,515 rules of today in this form and read them back with nothing lost:

```text
Plus | Minus(@numeric, @numeric) -> @promote
SUM(SMALLINT | INT, _...) -> BIGINT
CONCAT(any @binary...) -> VARBINARY
```

The branching forms fit the same syntax. The prototype does not run these yet:

```text
Case(BOOLEAN: BOOLEAN..., _: @common...) -> @common
In(_: @common, _: @common...) -> BOOLEAN
COALESCE(_: @common...) -> @first-known
```

### Syntax that is a function

PostgreSQL's own grammar turns `x AT TIME ZONE zone` into `timezone(zone, x)` and `trim(x)` into
`btrim(x)`. Rules for `TIMEZONE`, `BTRIM`, `CEIL`, `FLOOR`, `OVERLAY` and `POSITION` exist. So a
node with such a twin names it and its argument order, and has no rule of its own:

```toml
[syntax]
AtTimeZone = "TIMEZONE(1, 0)"
Position = "POSITION(0, 1)"
```

`r[sql.types.rule-agreement]` then holds by construction. `[[node]]` rules stay for syntax with
no twin: `LIKE`, `IN`, `BETWEEN`, `EXISTS`, `NOT`, `CASE`.

## The automaton

A signature looks one level deep, so the bottom-up tree automaton of the grammar is a table:
state of the left operand x state of the right operand -> rule. A state is one of 110 SQL types,
untyped, or a type no rule names. States no rule of an operator tells apart share a row or column. Payloads (array
elements, value sets, `DECIMAL` precision), names, scopes and facts are unbounded, so they
cannot be states: computed results and the code below them handle those.

Functions keep their name lookup and short scan: the median name has one rule and the longest
list, `SUM`, eleven.

## Prototype

Built on main `c111b92`, kept outside the repository. The 160 infix operator rules run on tables,
and 24 syntax nodes run on signatures. It gives the nodes rules of their own, before the review
pointed at the twins above.

| Check | Result |
|-------|--------|
| Tables against today's scan, in every dialect with rules, over versions and extensions | same rule and parameter in 1.9 billion cases |
| 202 queries on syntax nodes in 10 dialects against main | 22 differ in PostgreSQL and the same 22 in CockroachDB, each a parameter that was untyped; none elsewhere |
| Those parameters against PostgreSQL 16 | samples of `trim`, `position` and `overlay`, over `text` and `bytea`, agree |
| `sqlty-sql` tests | three mdtest assertions differ: one such parameter, two where `--explain` now names a rule |
| Instructions, operator-heavy query | -6.2% |
| Instructions, syntax-heavy query | +0.6% |
| Instructions, `sqlty-bench` query mix | -0.2% |
| Table data | 19 KB |
| Rust lines | analyzer about 130 more, tests included; `compile.rs` about 370 more |

So neither speed nor fewer lines is the reason to start. One source for each rule is; lines fall
with stages 4 to 7.

The review's lesson for the build: the first version typed the operand of each
`AT TIME ZONE $n` again, so a chain of them was quadratic. It now types an operand only where the
parameter depends on it. Main has that fault for `id + $1 + $2 + ...` (400 terms: 9.5 ms, 200:
2.5 ms).

## Stages

Each is one pull request, green alone, measured with `make bench-ab`.

| Stage | Content | Results change |
|-------|---------|----------------|
| 0 | Fix the first two rows of the table under Why and the quadratic chain on main, each with its regression test | yes |
| 1 | Operator tables replace the scan, prefix operators too; the equivalence test runs in the pull request, then goes with the scan | no |
| 2 | Syntax nodes: twins by name, the rest as signatures; then `CAST`, `EXTRACT`, `CONVERT` | parameters, `--explain`, the last row under Why |
| 3 | Signatures for every rule, converted by the script, with the same compiled output | no |
| 4 | Parameters and aggregate behavior in function rules; the `SIGNATURES`, aggregate and `hint_operand` lists go | parameters |
| 5 | One table of SQL types (category, rank, canonical name) and a common-type matrix per dialect | mixes the server rejects |
| 6 | `CASE`, `COALESCE`, `IF`, `NVL` share one shape; narrowing stays a function the shape calls | `IF` and `IIF` nullability |
| 7 | Table function columns as rules | no |

With the [typed core](2026-12-26-typed-sql-core.md): stage 1 can start now. Stage 2 waits for its
open stage 2 (#2384), which gives untyped literals a type of their own, so there is one definition
of untyped. Stage 5 waits for its stage 3: the `SqlType` tag is the state, where today a state
comes from comparing the type's name.

## Hosts

The engine changes, no host does (`r[hosts.minimal]`). Python, Go and TypeScript get the same
corrected types through `query` (`r[hosts.parity]`).

## Hostile input

A rule reads direct children only, but the type, nullability and parameter walks each type them.
A walk that types a child at every level is quadratic in a chain. So the parameter walk reads the
rule without typing operands where all rules of a node push the same types, and
`tests/scaling.rs` gets a chain and a nest of every node kind. The nesting limits stay.

## Stays in code

- Names, scopes, CTEs, stars, subquery columns, user functions and composite fields.
- `IS NOT NULL` facts, outer joins, what `AND`, `OR` and `CASE` branches prove.
- The walk of `INSERT` and `UPDATE` targets, and merging the uses of one parameter.
- JSON shapes, value-set union and its cap.

## Risks

- A signature can hide a type error the code caught: stage 2 compares every node with the server
  in `tests/test_pg_describe.py`, over `text` and `bytea`.
- The `generic` dialect takes the rules of other dialects for functions; a node with a twin would
  change `ceil` and `AT TIME ZONE` there. Stage 2 lists those changes or keeps them out.
- A twin's rules can be wrong where the node's code is right: `timezone(zone, date)` is untyped
  today. Stage 2 fixes the function's rule first.
- Generated rules (727 of 1,515) come from scripts, which stage 3 changes too.

## Open questions

1. Syntax: signatures, as above, or today's keys extended:

   ```toml
   node = "AtTimeZone"
   operands.value = ["TIMESTAMP"]
   type = "TIMESTAMPTZ"
   parameter.zone = "TEXT"
   ```

   Signatures read like the vendor's own tables and put several rows under one reference. Keys
   need no parser, but take three rules where one has three lines. Recommended: signatures.

2. Scope: all stages, or 0 to 2 first and then decide. Recommended: 0 to 2 first.
