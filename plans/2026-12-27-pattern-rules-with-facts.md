# Pattern rules that need a fact

Follow-up to [#2333](https://github.com/jirikuncar/sqlty/pull/2333) for
`r[diagnostics.rules.patterns.subjects]` and `r[diagnostics.rules.patterns.facts]`. Of the 34
rules that looked like patterns, 17 are compiled. 11 of the other 17 follow here; 6 stay code.

## Stages

One pull request each, so either can be dropped.

| Stage | Rules | Patterns decide |
|-------|-------|-----------------|
| 1 | `missing-concurrently`, `constraint-scan`, `table-rewrite`, `unknown-default-volatility`, `add-required-column`, `concurrently-in-transaction` | The shape; a fact exempts it |
| 2 | `missing-where`, `permissive-policy`, `user-editable-policy`, `unbatched-backfill`, `rerun-backfill` | Little: a named condition does most of the work |

Stage 1 replaces about 530 lines of `migrations.rs` (`judge`, `judge_op`, `judge_tokens`,
`add_column` and their helpers) with about 170 lines of patterns, plus the code that supplies
the facts. Stage 2 mostly moves messages out of code and gives five pages a generated "What it
matches".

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

A draft of every pattern goes through today's compiler with the new names added:

| | Patterns | States | Word classes |
|---|---|---|---|
| Today | 48 | 307 | 74 |
| Stage 1 | 85 | 508 | 104 |
| Stage 2 | 95 | 569 | 113 |

The table grows from about 45 KB to 106 KB and 129 KB. `Conditions` needs more than its 16
bits. Locks stay lazy. Measured with callgrind on `sqlty breaking` against main, per kind of
statement, and with `make bench-ab`; a stage that costs more than main outside noise does not
ship.

## Findings

Compared with main on the generated statements of #2333, with more `ALTER TABLE` actions,
index commands and transactions. One difference is meant:

```sql
-- one `missing-concurrently`, today two: PostgreSQL builds one index for both
ALTER TABLE users ADD COLUMN handle TEXT UNIQUE PRIMARY KEY;
```

## Hosts and inputs

The engine does the matching, so every host agrees (`r[hosts.parity]`). Hostile inputs: an
`ALTER TABLE` with thousands of actions, long names, nested defaults, `TRUNCATE ... CASCADE`
over a chain of keys; each gets a case in `tests/scaling.rs`.

## Stays code

- `null-write`, `nullable-write`, `literal-write`, `unmatched-literal`, `nullable-not-in` and
  `leading-wildcard-like`: the shape is one line, and the message, the fix or both come from the
  inferred type, the nullability or the indexes of a column in scope. A pattern would only name
  a condition that is the whole rule.
- The 8 rules about several statements, and the 62 about names, joins and Python.

## Risks

- The code that supplies the facts may take back much of what stage 1 removes.
- `strong_lock`, which `missing-lock-timeout` reads, is decided in the replaced branches and
  must come from the locks instead; `VACUUM (SKIP_LOCKED)` and `CREATE TABLE ... REFERENCES`
  are its exceptions today and stay so.
