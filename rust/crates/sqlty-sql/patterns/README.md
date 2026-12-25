# Rule patterns

Migration rules that look at one statement, one file per rule, named after its page in
`docs/reference/rules/`. `build.rs` compiles them into one matcher
(`$OUT_DIR/rule_patterns.rs`). What matches: `r[diagnostics.rules.patterns.match]` in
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
| `contains`, `lacks` | Word sequences of which `__rest` has at least one, or none |
| `message` | `{x}` is what `__x` matched, `{X}` the same in capitals, `{found}` what `contains` found, `{type}` a column's type |
| `fix.type` | The type that replaces a column's |

`lacks = ["FOR"]` above tells a role from a `USER MAPPING FOR`: `FOR` is reserved, so no role
option is called that.

| Condition | Wildcard | Holds for |
|-----------|----------|-----------|
| `primary-key` | `__name` of a `column` | A single-column primary key that references no table and is no array |
| `identity` | `__name` of a `column` | A `GENERATED ... AS IDENTITY` column that is no array |
| `scalar` | `__name` of a `column` | A column that is no array |
| `always-true` | `__expr` of a `CHECK` | An expression that is true or null for every row |
