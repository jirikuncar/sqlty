# Divergences

Where code, docs or records disagree with the specification on main `ca8cb16`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D11 | `hosts.minimal` | code | the engine judging the arguments the analyzer describes |

## D11. Go writes the messages for a query's arguments

Spec: diagnostics live in the engine (`r[hosts.minimal]`). Whether Go assigns an argument
to a parameter of `P` is type information the analyzer keeps, but `checkArgs` and
`checkNamed` (`go/analyzer/analyzer.go`) and `checkTyped` (`go/analyzer/named.go`) also
count arguments, match `:name` to struct fields and map keys, and write
`param-count-mismatch` and `param-type-mismatch` themselves. Close: send each argument's
name, type and whether it fits, and judge them in the engine
([plan](../plans/2026-12-28-go-prepared-in-mappers.md), stage 1).
