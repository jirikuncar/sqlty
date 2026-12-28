# Rule patterns

Rules that look at one statement of a migration or a query, one file per rule, named after its page in
`docs/reference/rules/`. `build.rs` compiles them into one
deterministic automaton over the words of a statement (`automaton.rs`, written to
`$OUT_DIR/rule_patterns.rs`), so matching costs the same with one rule or all. What matches: `r[diagnostics.rules.patterns.match]` in
[spec/diagnostics.md](../../../../spec/diagnostics.md).

```toml
[[pattern]]
match = ["CREATE __kind __role __rest", "ALTER __kind __role __rest"]
where.kind = ["ROLE", "USER", "GROUP"]
contains = ["SUPERUSER", "BYPASSRLS"]
lacks = ["FOR"]
message = "gives the role `{FOUND}`"
```

| Key | Meaning |
|-----|---------|
| `match` | A pattern, or a list of alternatives, tried in order |
| `where.<wildcard>` | The values the wildcard may have, or a named condition |
| `when` | Named conditions of the statement or action, all of which hold |
| `except.<wildcard>` | The values it may not have |
| `contains`, `lacks` | Word sequences of which `__rest` has at least one, or none; only the last word of `contains` may be a wildcard |
| `message` | `{x}` is what `__x` matched, `{X}` the same in capitals, `{found}` what `contains` found, `{type}` a column's type, `{statement}` a query's `COPY` or `SET`; the values of a fact are below |
| `fix.type` | The type that replaces a column's |

`lacks = ["FOR"]` above tells a role from a `USER MAPPING FOR`: `FOR` is reserved, so no role
option is called that.

`function __name(__rest)` matches a call; `__rest` includes the closing parenthesis, so
`lacks = [", true)"]` looks at the last argument.

`compare __column = __value` matches a comparison of a query and `assign __column = __value` a
column it writes. There `where.column = ["*password*"]` lists parts of a name, and `contains`
lists calls, as `md5(__rest)`, found at any depth of the value: each is a pattern of its own,
which counts only inside such an expression.

The tables of a statement are known for `TRUNCATE __tables CASCADE` and `CREATE INDEX
CONCURRENTLY IF NOT EXISTS ON __table`, which leave out the options and the index name.

`ALTER TABLE __table ...` matches each action by itself, as `ADD COLUMN __column __type __rest`,
`ALTER COLUMN __column TYPE __new __rest` or `ADD CHECK __rest`: `IF EXISTS`, `ONLY`, the name of
a constraint, `SET DATA` and what stands in parentheses are left out, and `COLUMN` is added.
`{table}` is the name as PostgreSQL folds it, without `public`.
`partition OF __table DEFAULT __default` matches a partition with bounds that a statement
creates or attaches, when its table has a default partition.

`query UPDATE __table` and `query DELETE FROM __table` match such a statement of a query without a
`WHERE`, and `query UPDATE __table WHERE __expr` one with it.
`policy __policy ON __table USING (__expr) __rest`, or `WITH CHECK (__expr)`, matches a clause of a
policy; `__rest` is the names and the strings its expression reads, and `{policy}` and
`{table}` are the names as PostgreSQL folds them, without a schema.
`UPDATE __table __rest`, `DELETE FROM __table __rest` and `INSERT INTO __table __rest` match a
migration statement SQLTy parses, with `{table}` as PostgreSQL folds it.

`write __column = __value` matches a value a query writes to a column of the schema.
`condition __column = __value`, `IN (__value)`, `LIKE __pattern`, `NOT IN (SELECT __column)` and
`NOT IN (__list)` match a comparison. `{column}` is `table.column`: the last name of the
table for a write and an index, the name the query gives it otherwise.

| Value | Is |
|-------|----|
| `{locks}`, `{them}` | The locks of the statement; `it` for one table, `them` otherwise |
| `{lock}` | Its locks on the tables the action names |
| `{held}` | The locks on them that the transaction holds |
| `{remedy}` | How to run the statement outside the transaction, under the tool that runs the migration |
| `{call}` | The function that makes a default volatile or unclassified |
| `{type}`, `{using}` | The new type of a column and the expression that converts it |
| `{listed}`, `{values}` | The values the schema allows the column, and the constants written to it or compared with it |
| `{read}` | The column a subquery reads |
| `{wildcard}`, `{index}` | The first character of a pattern and the kind of index the column has |

The rule's page lists its patterns in words, from the file and the last column below: put
`<!-- generated:patterns -->` and `<!-- /generated:patterns -->` on the page and run
`make generate-docs`.

| Condition | Wildcard | Holds for |
|-----------|----------|-----------|
| `primary-key` | `__name` of a `column` | A single-column primary key that references no table and is no array |
| `identity` | `__name` of a `column` | A `GENERATED ... AS IDENTITY` column that is no array |
| `scalar` | `__name` of a `column` | A column that is no array |
| `existing` | `__table` of a statement | A table that can hold rows: not one these migrations create and leave empty |
| `referencing` | `__table` of an `ALTER TABLE` action | A table that can hold rows (not one these migrations create and leave empty) with a foreign key to or from it, or that SQLTy does not know |
| `referenced` | `__tables` of a statement | A list with a table that a foreign key references, or that SQLTy does not know, unless these migrations create them all and leave them empty |
| `always-true` | `__expr` of a `CHECK` | An expression that is true or null for every row |
| `unproven` | `__column` of an `ALTER TABLE` action | A column without a validated `CHECK (column IS NOT NULL)` |
| `unproven` | `__partition` of an `ALTER TABLE` action | A table that can hold rows and has no validated `CHECK` of the bounds with a `NOT NULL` key |
| `unproven` | `__default` of a `partition` | A default partition that can hold rows and has no validated `CHECK` on the partition key |
| `converted` | `__new` of an `ALTER TABLE` action | A type stored as the old one, with a `USING` that changes the values |
| `stored-differently` | `__new` of an `ALTER TABLE` action | A type stored differently from the old one, or whose old one SQLTy does not know |
| `true-by-accident` | `__expr` of a query | An expression that is true for every row, other than a bare `true` |
| `true` | `__expr` of a `policy` | An expression that is true for every row |
| `unbatched` | `__table` of an `UPDATE` or `DELETE` | A table that can hold rows, whose `WHERE` has no `BETWEEN`, no `LIMIT` in a subquery and no listed key |
| `refilled` | `__table` of an `INSERT` | A table that can hold rows and that a `SELECT` which does not read it fills, without `ON CONFLICT` |

| Condition | In | Holds when |
|-----------|----|------------|
| `locking` | `when` | The table can hold rows, and the statement takes a lock on it that blocks writes |
| `unpartitioned` | `when` | The table of the index is not partitioned |
| `in-transaction` | `when` | A transaction block is open |
| `held` | `when` | The transaction already holds a lock on the table that blocks writes |
| `run-by-tool` | `when` | A migration tool opened the transaction |
| `every-table` | `when` | The command names no table |
| `volatile-default` | `when` | The default calls a volatile function |
| `unclassified-default` | `when` | The default calls a function whose volatility SQLTy does not know |
| `permissive` | `when` | The policy is not `RESTRICTIVE` |
| `not-null` | `__column` of a `write` | A column the schema declares `NOT NULL` |
| `null` | `__value` of a `write` | `NULL`, cast or not |
| `nullable` | `__value` of a `write` | An expression that can be null, other than `NULL` |
| `nullable` | `__column` of a `condition` | A column that can be null |
| `unlisted` | `__value` of a `write` or a `condition` | A constant the schema never allows the column, or a list of only such constants |
| `holding-null` | `__list` of a `condition` | A list with a `NULL` |
| `indexed` | `__column` of a `condition` | A column that a B-tree or hash index starts with, that no other index holds, in a query of one table with no other indexed condition |
| `open` | `__pattern` of a `condition` | A pattern that starts with `%` or `_` |
