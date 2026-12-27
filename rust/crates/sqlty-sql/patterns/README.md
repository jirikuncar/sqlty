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
| `except.<wildcard>` | The values it may not have |
| `contains`, `lacks` | Word sequences of which `__rest` has at least one, or none; only the last word of `contains` may be a wildcard |
| `message` | `{x}` is what `__x` matched, `{X}` the same in capitals, `{found}` what `contains` found, `{type}` a column's type, `{statement}` a query's `COPY` or `SET` |
| `fix.type` | The type that replaces a column's |

`lacks = ["FOR"]` above tells a role from a `USER MAPPING FOR`: `FOR` is reserved, so no role
option is called that.

`function __name(__rest)` matches a call; `__rest` includes the closing parenthesis, so
`lacks = [", true)"]` looks at the last argument.

`compare __column = __value` matches a comparison of a query and `assign __column = __value` a
column it writes. There `where.column = ["*password*"]` lists parts of a name, and `contains`
lists calls, as `md5(__rest)`, found at any depth of the value: each is a pattern of its own,
which counts only inside such an expression.

The tables of a statement are known for `TRUNCATE __tables CASCADE`, `ALTER TABLE __table
DISABLE TRIGGER __trigger` and `CREATE INDEX CONCURRENTLY IF NOT EXISTS ON __table`, which
leave out the options and the index name.

The rule's page lists its patterns in words, from the file and the last column below: put
`<!-- generated:patterns -->` and `<!-- /generated:patterns -->` on the page and run
`make generate-docs`.

| Condition | Wildcard | Holds for |
|-----------|----------|-----------|
| `primary-key` | `__name` of a `column` | A single-column primary key that references no table and is no array |
| `identity` | `__name` of a `column` | A `GENERATED ... AS IDENTITY` column that is no array |
| `scalar` | `__name` of a `column` | A column that is no array |
| `existing` | `__table` of a statement | A table that can hold rows: not one these migrations create and leave empty |
| `referencing` | `__table` of a statement | A table that can hold rows (not one these migrations create and leave empty) with a foreign key to or from it, or that SQLTy does not know |
| `referenced` | `__tables` of a statement | A list with a table that a foreign key references, or that SQLTy does not know, unless these migrations create them all and leave them empty |
| `always-true` | `__expr` of a `CHECK` | An expression that is true or null for every row |
