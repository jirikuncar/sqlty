# Pattern rules that need a fact

Follow-up to [#2333](https://github.com/jirikuncar/sqlty/pull/2333) for
`r[diagnostics.rules.patterns.subjects]` and `r[diagnostics.rules.patterns.facts]`. Of the 34
rules that looked like patterns, 17 are compiled. The other 17 follow on three branches.

## Branches

The maintainer chose on 2026-12-27 to move all 17 and that every branch uses fewer
instructions and fewer allocations than main.

| Branch | Rules |
|--------|-------|
| 1, built | `missing-concurrently`, `constraint-scan`, `table-rewrite`, `unknown-default-volatility`, `add-required-column`, `concurrently-in-transaction` |
| 2 | `missing-where`, `permissive-policy`, `user-editable-policy`, `unbatched-backfill`, `rerun-backfill` |
| 3 | `null-write`, `nullable-write`, `literal-write`, `unmatched-literal`, `nullable-not-in`, `leading-wildcard-like` |

In branches 2 and 3 a named condition does most of the work: they move messages out of code and
give the pages a generated "What it matches".

## Format

```toml
# missing-concurrently
[[pattern]]
match = "REINDEX __rest"
when = ["locking"]
message = "{locks} until it finishes: reindex `CONCURRENTLY`"

# constraint-scan
[[pattern]]
match = "ALTER TABLE __table ALTER COLUMN __column SET NOT NULL"
when = ["locking"]
where.column = "unproven"
message = "{lock} while `SET NOT NULL` scans it for NULLs: ..."

# add-required-column
[[pattern]]
match = "ALTER TABLE __table ADD COLUMN __column __type __rest"
when = ["locking"]
except.type = ["smallserial", "serial2", "serial", "serial4", "bigserial", "serial8"]
contains = ["NOT NULL", "PRIMARY KEY"]
lacks = ["DEFAULT", "GENERATED"]
message = "adding `{column}` as NOT NULL without a DEFAULT fails when `{table}` has rows: ..."
```

| `when` | Holds when |
|--------|------------|
| `locking` | The statement takes a lock that blocks writes on a table these migrations did not create, or created and filled |
| `unpartitioned` | The table of an index is not partitioned |
| `in-transaction` | A transaction block is open |
| `held` | The transaction holds such a lock on the table |
| `every-table` | A `REPACK` names no table |
| `volatile-default`, `unclassified-default` | `r[diagnostics.migrations.default-volatility]` says so |

`locking` is false for `CONCURRENTLY` and for a table the migrations create, which is what most
of the replaced branches test one by one.

## Cost

Instructions, allocations and allocated bytes of `migrations::check` and of the query analysis,
per kind of statement, with and without findings, against main. A branch that is not lower in
all of them does not ship, unless it reports more: 1,000 `VALIDATE CONSTRAINT` in one statement
take 14% more instructions for 1,000 findings instead of one.

## Findings

Compared with main on the generated statements of #2333, with more `ALTER TABLE` actions,
index commands and transactions. No finding is lost but the first of these:

- `ADD COLUMN handle TEXT UNIQUE PRIMARY KEY` reports `missing-concurrently` once, because
  PostgreSQL builds one index for both. Today it reports two.
- Each `VALIDATE CONSTRAINT` of a statement under a lock is reported, not only the first.
- An `ALTER TABLE` that sqlparser cannot read, or that writes `users *`, is judged.
- `add-required-column` and `disable-trigger-all` name a table as the schema does: `users` for
  `public.users`.

## Hosts and inputs

The engine does the matching, so every host agrees (`r[hosts.parity]`). Hostile inputs: an
`ALTER TABLE` with thousands of actions, long names, nested defaults, `TRUNCATE ... CASCADE`
over a chain of keys; each gets a case in `tests/scaling.rs`.

## Stays code

The 8 rules about several statements, and the 62 about names, joins and Python.

## Risks

- The code that supplies the facts may take back much of what stage 1 removes.
