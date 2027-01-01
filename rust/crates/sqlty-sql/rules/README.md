# Inference rules

The result type and nullability of SQL operators and built-in functions are declared here, in
`*.inference.toml` files, as signatures, instead of in `match` arms of the analyzer. `build.rs`
compiles them into static data (`$OUT_DIR/inference_rules.rs`), so nothing is read or parsed
at run time. `automata.rs` turns the rules of an operator into one table per dialect: operand
types that no rule tells apart share a class, and the cell of two classes names the rule to
use. A cell names several only when a server version or an extension can rule out the first.

```toml
# rules/postgres/json.inference.toml
[[rule]]
id = "postgres.json.arrow-json"
signatures = ["Arrow(JSON, _) -> JSON"]
dialects = ["postgres"]
nullability = "nullable"
reference.postgres = "PostgreSQL 17 documentation, 9.16.1, Table 9.45 json and jsonb Operators (json -> text)"
versions.postgres = ">=0"
docs.postgres = "functions-json.html#FUNCTIONS-JSON-OP-TABLE"
reasoning = "`->` on a json value gives json; a missing member gives NULL."
```

## Format

| Key | Required | Meaning |
|-----|----------|---------|
| `id` | yes | Unique name, `<directory>.<topic>.<name>` |
| `signatures` | yes | One or more [signatures](#signatures), the operand types that choose the rule and its result; each applies on its own, under the same id |
| `dialects` | in a dialect directory | `postgres`, `mysql`, `sqlite`, `clickhouse`, `duckdb`; a rule in `common/` has none and applies to every dialect |
| `nullability` | for a function | One of the nullabilities below; `operands` by default for an operator |
| `shadows` | no | Ids of later rules of the same tier this one takes precedence over where both match |
| `extension` | no | The PostgreSQL extension that defines the function or operator: the rule applies only to a schema that runs `CREATE EXTENSION` for it (see [Extensions](#extensions)) |
| `reference.postgres`, `reference.mysql`, `reference.sqlite`, `reference.duckdb`, `reference.clickhouse` | one at least | The documentation of that database the rule follows: product, version, section. `--explain` and hover show the configured dialect's, or all of them for a dialect none documents |
| `versions.<database>` | with each `reference` | The server versions the rule holds for, `>=X` or `>=X,<Y`: the release that added the function or operator, `>=0` when none is known. With `version` set, a rule whose versions do not admit the oldest allowed version types nothing, nor does any rule a function the oldest lacks (the function catalog's last column) |
| `docs.<database>` | with each `reference` | The page of that documentation the rule follows, relative to the manual (`functions-string.html#FUNCTIONS-STRING-SQL`), or an `https://` URL for documentation outside it (PostGIS, pgvector). Links name the oldest allowed version's manual (`src/docs.rs` lists the published ones) |
| `reasoning` | yes | Why, in one sentence |

### Signatures

```text
Names(types: parameter, ...) -> type
```

| Part | Meaning |
|------|---------|
| `Names` | One name, or several joined by `\|`. An upper-case name is a function. Any other is an operator: a sqlparser `BinaryOperator` variant (`LongArrow`, `Plus`, ...), `Custom:<<=` for an operator sqlparser keeps as text (or reads in `OPERATOR(...)`), or `Prefix:DoubleAt` for a `UnaryOperator` variant, which has one operand |
| `types` | SQL types the operand may have, joined by `\|`; `_` admits any |
| `: parameter` | The SQL type (`TEXT`, `ARRAY<TEXT>`, ...) a placeholder there gets when the other operand matches |
| `...` | Any number of further arguments. Every function signature ends with it or a count: the function catalog has the arity |
| `T{2}` | Both operands of an operator have type `T` |
| `any T...`, `any T{n}` | At least one of the remaining, or of the next `n`, arguments has type `T` |
| `-> type` | The result: a canonical SQL type (`TEXT`, `JSONB`, ...) or one of the results below |

Operand types are the canonical names the analyzer gives (`INT`, `BIGINT`,
`DECIMAL`, `TEXT`, `JSONB`, `TIMESTAMPTZ`, ...; see `names` in
[`types.toml`](#sql-types)), `ARRAY` for any array, `ARRAY<INT>` for an integer array (which `ARRAY` also matches), or a class: `@integer`, `@numeric`,
`@unsigned` (MySQL's unsigned integers), `@text`, `@temporal` (dates, times and
timestamps), `@json`, `@address` (`INET`, `CIDR`), `@array`, `@binary`, `@range`. A string literal is
`TEXT`, a number literal `INT`, `DECIMAL` or `DOUBLE`. In arithmetic, a
placeholder or `NULL` operand takes the other operand's type.

A parameter type types a placeholder operand, as `analyze_params` reports it: in
`doc -> $1` with a `jsonb` `doc`, the rule below makes `$1` text. Only the other
operand's types are checked, so one rule can give both sides' parameter types
(`jsonb @> jsonb`). The first rule of the operator that gives a type wins.
`: @common` gives the type of the other operand, as in `n + $1`.

An argument of a function takes the parameter type of its position, and `: T...`
types every further one. `: @common` gives the type of the other `: @common`
arguments, as in `COALESCE(_: @common...) -> @first-known`.

```toml
[[rule]]
id = "postgres.json.arrow-jsonb"
signatures = ["Arrow(JSONB, _: TEXT) -> JSONB"]
dialects = ["postgres"]
nullability = "nullable"
reference.postgres = "PostgreSQL 17 documentation, 9.16.1, Table 9.45 json and jsonb Operators (jsonb -> text → jsonb)"
versions.postgres = ">=0"
docs.postgres = "functions-json.html#FUNCTIONS-JSON-OP-TABLE"
reasoning = "`->` on a jsonb value gives jsonb; a missing member or element gives NULL."
```

| Result | Type |
|--------|--------|
| a SQL type | That type |
| `@any` | Any value, `typing.Any` |
| `@unknown` | Untyped |
| `@left`, `@right` | The type of that operand |
| `@common` | The common type of both operands, as `CASE` and `UNION` unify them |
| `@appended` | An array of the common type of the elements and the other operand (PostgreSQL's `||`) |
| `@promote` | The wider number: `SMALLINT` < `INT` < `BIGINT` < `DECIMAL` < `REAL` < `DOUBLE` |
| `@promote-decimal` | `@promote`, and at least `DECIMAL` |
| `@promote-left` | The canonical type of the left number's rank |

| `nullability` | NULL when |
|---------------|-----------|
| `operands` | an operand is |
| `nullable` | always possible, such as a missing JSON member |
| `non-null` | never |
| `short-circuit` | an operand is, the right side read under what the left proves (`AND`, `OR`) |
| `nonzero-divisor` | the divisor is zero, unless it is a number other than zero; else as `operands` |

### Function rules

A signature of an upper-case name types a call of a built-in function by its first two
arguments:

```toml
[[rule]]
id = "postgres.aggregate.sum-integers"
signatures = ["SUM(SMALLINT | INT, _...) -> BIGINT"]
dialects = ["postgres"]
nullability = "aggregate"
reference.postgres = "PostgreSQL 17 documentation, 9.21, Table 9.60 General-Purpose Aggregate Functions (sum ( integer ) → bigint)"
versions.postgres = ">=0"
docs.postgres = "functions-aggregate.html#FUNCTIONS-AGGREGATE-TABLE"
reasoning = "Summing small integers widens to bigint so the sum fits."
```

`@known` admits any typed argument. `TS_HEADLINE(_, JSON | JSONB, _...)` reads the second argument
only. `CONCAT(any @binary...)` types MySQL `CONCAT('a', bytes_col)` as a binary string, and
`EXPORT_SET(_, any @binary | BIT{3})` reads the strings of
`EXPORT_SET(bits, on, off, separator, number_of_bits)`. `nullability` is required:

| `nullability` | NULL when |
|---------------|-----------|
| `non-null` | never, even for NULL arguments (`ROW_NUMBER`, `NUM_NULLS`) |
| `nullable` | always possible, also for non-null arguments (`NULLIF`, `JSON_EXTRACT`) |
| `strict` | an argument is (`LOWER`) |
| `all-arguments` | every argument is (`GREATEST`) |
| `fallback` | every argument is, and only the last may stand in for the others (`COALESCE`): a placeholder before it is nullable |
| `leading(k)` | one of the first `k` arguments is (`CONCAT_WS`, `leading(1)`) |
| `aggregate` | an aggregate's group is empty or all NULL |
| `aggregate-nullable` | as `aggregate`, or a group has too few rows (`STDDEV` of one) |
| `aggregate-valued` | an aggregate's group is empty: NULL values are kept (`ARRAY_AGG`) |
| `aggregate-non-null` | never, over no rows either (`COUNT`) |
| `branches` | a result that can be reached is, or none is and there is no `otherwise`; goes with `@branches` |
| `code` | `analyzer/nullability.rs` decides from the call (`LAG`'s default) |

A dialect that differs from `common/` overrides it with its own rule: `common/` makes
`CONCAT` `non-null`, and `mysql/` makes it `strict`. An `aggregate*` rule is
also what makes a name an aggregate in its dialect. A call whose rule is `strict`,
`aggregate` or `aggregate-nullable` narrows `WHERE f(col) IS NOT NULL` to `col`: `lower` of a text column does,
`lower` of a range, which is `nullable`, does not.

The result is a SQL type (`TEXT`, `ARRAY<INT>`, ...) or computed. A `(k)` names
argument `k`, counting from 0:

| Result | Type |
|--------|--------|
| `@any` | Any value, `typing.Any` |
| `@unknown` | Untyped |
| `@void` | `void`: Python `None` |
| `@code` | `SUM` of what no rule types keeps its schema lookup |
| `@ordered` | The type of the `WITHIN GROUP` value, else of argument 0; an array of it for an array of fractions (`PERCENTILE_DISC`) |
| `@ordered-mean` | `@ordered`, but `DOUBLE` for anything except an interval (`PERCENTILE_CONT`) |
| `@ordered-median` | `@ordered`, as the type `MEDIAN` gives it (DuckDB's `PERCENTILE_CONT`) |
| `@argument`, `@argument(k)` | The type of argument 0 or `k` (0 or 1), value set included, as `MIN` and `MAX` return one of the values |
| `@argument-as TYPE` | The first argument's Python type under another SQL type |
| `@argument-type(k)` | The type of argument `k`, whatever value it computes (`ABS`) |
| `@same(k)` | Argument `k`'s type and values (`LAG`) |
| `@compared` | The first operand's type in `first = second` (PostgreSQL's `NULLIF`) |
| `@common` | The common type of the first two arguments (PostgreSQL's `MOD`) |
| `@element(k)` | The element type of array argument `k` (`UNNEST`) |
| `@array(k)` | An array of argument `k`'s type (`ARRAY_AGG`) |
| `@first-known` | The first argument of known type, skipping `NULL` and placeholders (`COALESCE`) |
| `@branches` | The common type of the results, as in `IF(condition, result, ..., otherwise)` and `CASE`, each read under what its condition proves |
| `@branches-present` | `@branches`, where the condition is that the argument is not NULL (`NVL2`) |
| `@str-to-date(k)` | MySQL `STR_TO_DATE`: `DATE`, `TIME` or `DATETIME`, by the parts the literal format at `k` reads |
| `@bound` | The element type of a range argument, else `TEXT` (PostgreSQL `lower`, `upper`) |
| `@mean` | `DOUBLE` for floats, `INTERVAL` for intervals, else `DECIMAL` (`AVG`) |
| `@real` | `DOUBLE` for floats and integers, `DECIMAL` for exact numbers (`SQRT`) |
| `@scaled` | `@real`, but `DECIMAL` with a second argument (`ROUND(x, 2)`) |
| `@trunc(k)` | A timestamp argument's type, `TIMESTAMPTZ` for a date (`DATE_TRUNC`) |
| `@date-add` | MySQL `DATE_ADD(d, INTERVAL n unit)`, typed as `d + INTERVAL n unit` |
| `@timestamp-add` | MySQL `TIMESTAMPADD`: a `DATE` for day units and coarser, else `DATETIME` |
| `@integral` | MySQL `CEIL`, `FLOOR`: an integer for an exact number, `DOUBLE` for an approximate one |
| `@series` | `generate_series`: the common type of the bounds, small integers widened to `INT`, dates to `TIMESTAMPTZ` |
| `@text(k)` | `TEXT`, or argument `k`'s type when it is a binary or bit string |
| `@random` | `DOUBLE`; `random(min, max)` gives the type of the bounds |
| `@date-part(k)` | DuckDB `date_part`: `DOUBLE` for the literal part `epoch` or `julian` at `k`, else `BIGINT` |

A computed result is a variant of `Returns` (`analyzer/inference.rs`), listed in
`FUNCTION_RESULTS` (`compile.rs`). Add one there when no SQL type fits: the rule still
carries the reference and reasoning.

### Syntax rules

SQL with a grammar of its own is typed as a function over its operands. A form that stands for
a function takes that function's rules, so both spellings agree: `x AT TIME ZONE zone` is
`TIMEZONE(zone, x)`, and `CEIL`, `FLOOR`, `OVERLAY(s, new, from, for)`, `POSITION(part, s)`,
`SUBSTRING(s, from, for)` and `TRIM(s, characters)` are what their syntax reads. Any other form
has a name in `NODES` (`compile.rs`), after sqlparser's `Expr` variant:

```toml
signatures = ["Like | ILike | SimilarTo(_: TEXT, _: TEXT) -> BOOLEAN"]
```

It needs no `...`, as its operands are fixed. `Is` is every `IS` test. `Extract` and `Prefixed`
may name the word they read, `Extract:EPOCH(_...) -> DOUBLE`; those rules come first. Without a
rule a form is untyped, and NULL when an operand is. `code` leaves nullability to
`analyzer/nullability.rs` (`IN` over a subquery).

Two states of an argument of a function or of syntax are no SQL type:

| Operand | Admits |
|---------|--------|
| `@untyped` | A string literal, `NULL` or a placeholder, which takes its type from the call: `timezone('UTC', '2024-01-01')` |
| `@absent` | An argument the call does not have |

### Common types

Two names stand for no SQL of their own. `CommonType(a, b)` is the type of a column or
expression that takes either value: the branches of `CASE`, the arguments of `COALESCE` and the
operands of a set operation, folded from the left. `ComparedType(a, b)` is the type PostgreSQL's
`NULLIF(a, b)` reads `a` as. The analyzer unifies literals, `NULL`, arrays and value sets
first. Nested sets, narrowest first, give the narrowest type that holds both:

```toml
signatures = [
    "CommonType(UTINYINT{2}) -> UTINYINT",
    "CommonType(TINYINT | UTINYINT | SMALLINT{2}) -> SMALLINT",
]
```

`--explain` does not name these rules, so an mdtest asserts the column's type instead
(`tests/mdtest/type_inference/common_types.md`).

## SQL types

`types.toml` lists what the SQL types have in common:

| Key | Meaning |
|-----|---------|
| `names` | Every type a signature may name |
| `ranks` | The numbers, narrowest first, for `@promote`; the first name of a rank is its result |
| `converted.<dialect>` | Types arithmetic in that dialect reads as a number, and which |
| `categories` | PostgreSQL's type categories: values of two categories neither compare nor unify |
| `classes` | The `@` classes of signatures, which the other lists may name too |

## Rows of table functions

`*.rows.toml` files say what a function returns in `FROM`, one signature each, next to a
`reference` and the `dialects` of the file:

```toml
"JSONB_EACH_TEXT(_...) -> SETOF ROW(key TEXT, value TEXT?)"
"PG_CONTROL_SYSTEM(_...) -> ROW(pg_control_version INT?, system_identifier BIGINT?)"
"REGEXP_MATCHES(_...) -> SETOF @scalar"
"UNNEST(TSVECTOR, _...) -> SETOF ROW(lexeme TEXT, positions ARRAY<SMALLINT>?)"
```

- `SETOF` marks a function that returns any number of rows; PostgreSQL rejects those in
  `WHERE`, and a select list with one returns several rows.
- `ROW(...)` gives the columns. `?` marks one that can be NULL, and `@unknown` one without a
  type.
- `@scalar` is one column, named after the function, of the type the function rules give it;
  `@scalar?` also takes its nullability from them, for a function that returns NULL values.
- Operand types before `_...` choose between signatures of a function, the first match wins.

Dialects read each other's rows as they read [rules](#dialects-that-read-others-rules).

## How a rule is chosen

For `left op right`, the rules of `op` are tried in order: those of the dialect
directories first, then those of `common/`, each in file order. The first rule
whose dialect and operand types match gives the type and nullability. An
operator with no matching rule is typed by the analyzer's code
(`analyzer/operators.rs`, `analyzer/nullability.rs`).

The operands are typed only when a rule of the operator lists operand types.

## Extensions

`rules/postgres/extensions/` types what PostgreSQL extensions add, one file per extension.
Its rules are tried before the other PostgreSQL rules. A rule with `extension = "hstore"`
applies once the schema runs `CREATE EXTENSION hstore` (with any `SCHEMA` or `VERSION`),
until `DROP EXTENSION` or `DROP SCHEMA ... CASCADE` of its schema; a call qualified with
that schema (`ext.akeys(tags)`) is the extension's function. Without the extension the
call stays untyped, and `unknown-function` names the `CREATE EXTENSION` it lacks. An
operator on a type only the extension defines, such as `hstore -> text`, needs no
`extension`: the operand's type proves it. Neither hides nor conflicts with the rules
after it, so it needs no `shadows` for them.

```toml
[[rule]]
id = "postgres.hstore.arrays"
signatures = ["AKEYS | AVALS | HSTORE_TO_ARRAY | SLICE_ARRAY(_...) -> ARRAY<TEXT>"]
dialects = ["postgres"]
extension = "hstore"
nullability = "strict"
reference.postgres = "PostgreSQL 17 documentation, F.17.2 hstore Operators and Functions, hstore Functions (akeys, avals, hstore_to_array → text[])"
versions.postgres = ">=0"
docs.postgres = "hstore.html#HSTORE-OPS-FUNCS"
reasoning = "Each returns the keys, values or pairs as a `text[]`, NULL only for a NULL argument."
```

`PG_EXTENSIONS` in `compile.rs` lists the extensions rules may name. The
mdtest of each, `tests/mdtest/postgres/<extension>.md`, runs against a live server in
`tests/test_pg_describe.py`.

## Dialects that read others' rules

`rules/dialects.toml` lists the dialects with no rules of their own that read the rules
of others:

```toml
[generic]
extends = ["postgres", "mysql", "sqlite"]
reasoning = "Generic SQL has no vendor of its own. ..."
```

A function or operator of such a dialect takes the rules of the first dialect in
`extends` that has any for it, then those of `common/`. `generic` reads `GREATEST` and
`CBRT` from PostgreSQL, `RAND` from MySQL, and `IIF` from SQLite. The compiler adds the
dialect to the rules it reads, so lookup stays a `match`. A dialect that has rules of its
own, or an unknown dialect in `extends`, fails the build.

## What fails the build

`cargo build` fails, naming the rule id and its file, for:

- malformed TOML or an unknown key;
- an empty `reference` or `reasoning`, a `reference` of another dialect than
  `postgres`, `mysql`, `sqlite`, `duckdb` or `clickhouse`, or a duplicate `id`;
- an unknown dialect, operand type, result type or nullability;
- a signature that does not parse, or a function signature without `...` or a count;
- an operator that is not a variant name (`rustc` then checks the variant
  exists: the generated `match` names it as `BinaryOperator::<name> { .. }`);
- a rule in `common/` with `dialects`, or a dialect rule without them;
- an `extension` not in `PG_EXTENSIONS`, or on a rule outside
  `rules/postgres/extensions/` or of another dialect than `postgres`;
- a rule an earlier rule of the same tier and operator covers entirely: it
  would never apply;
- a partial overlap with a different result or nullability: operands two rules
  of the same tier match, unless an even earlier rule decides them, the earlier
  rule is strictly narrower (a specific case before the general one), or the
  earlier rule lists the later one in `shadows`. Otherwise file order would
  decide silently.
- a signature in a `*.rows.toml` file that an earlier one of its function hides;
- a dialect rule that repeats a `common/` rule, with the same operands, type and
  nullability: the dialect inherits it already. It stays when another rule of the
  dialect would catch its operands first.

`tests/inference_compiler.rs` covers each case.

## What stays in code

`analyzer/operators.rs` keeps one case rules cannot express: MySQL
`date ± INTERVAL n unit`, where the unit decides between `DATE` and `DATETIME`.
It is typed before the rules are tried. Function results that need code are the computed
results above: each rule still names the functions it covers. `analyzer/table_functions.rs`
reads the rows of `unnest` from its arrays and those of `json_populate_record` from the
schema. A built-in no rule types leaves its column untyped.

## Adding a rule

1. Put it in `rules/common/` when PostgreSQL, MySQL and SQLite all have the
   function or operator and agree on it: ClickHouse and the other dialects then
   type it too. One only some of them have stays in their directories, with
   `dialects`, so the others still report `unknown-function` for it.
2. Check the `reference` against the vendor documentation of the version the
   tests target (PostgreSQL 17 for the fidelity tests, or the later release that added the
   function, MySQL 8.4, SQLite 3, DuckDB 2.0) and
   cite the section and table. The ISO standard is not freely available, so it
   is not cited.
3. Delete the `match` arm the rule replaces: a behaviour lives in one place.
4. Add a column typed by the rule, with its `-- rules:` assertion, to
   `tests/mdtest/type_inference/rule_coverage.md`;
   `test_every_inference_rule_is_asserted` fails until some assertion names it.
5. Add an mdtest for any case none covers, and run `make test` and
   `make bench-rust`.

## Generated rules

`rules/postgres/records.rows.toml` is written by `scripts/compat/pg_record_functions.py` from
the OUT parameters of `pg_proc`.

`rules/duckdb/catalog.inference.toml` is written by `scripts/generate_duckdb_rules.py`
from DuckDB's own catalog, `duckdb_functions()`, and the types DuckDB describes for a
call of each overload; `tests/mdtest/duckdb/catalog.md` asserts its rules. A function
a hand-written rule names is left to that rule. `tests/test_duckdb_types.py` fails when
the file is out of date, and when DuckDB types a call of any built-in differently.

## Design notes

These settle the review of the first proposal in
[#350](https://github.com/jirikuncar/sqlty/issues/350).

- **Operators are sqlparser variants.** `->>` is `LongArrow` and `#>>` is
  `HashLongArrow`, not `Custom("->>")`; `rustc` validates the names. Only
  operators sqlparser keeps as text (`<<=`, `>>=`) use `Custom:`, the one
  string comparison at run time. A prefix operator (`@@ box`) is `Prefix:` and
  a `UnaryOperator` variant: it has one operand, its type is a SQL
  type or `@right`, and it is NULL when its operand is.
- **Types are SQL types.** The analyzer works on `Typed` values and derives the
  Python type later, so operand predicates and results are SQL types.
- **Type and nullability are two outputs.** A rule gives both, but nullability
  `operands` defers to the operands' own nullability, which keeps the narrowing
  of `Facts` (CHECK groups, `IS NOT NULL` proofs) in `nullability.rs`. `AND` and
  `OR`, which learn facts for their right side, stay in code.
- **Per-dialect results.** A dialect directory overrides `common/`, so `SUM`
  and the other aggregates can get their PostgreSQL, MySQL and SQLite results
  side by side ([#354](https://github.com/jirikuncar/sqlty/issues/354)).
- **What rules cannot express stays in code**, documented where it lives: a
  result that depends on a literal value (division by a non-zero constant), an
  interval's unit, or facts learned from the left side.
- **No Cargo feature for `--explain`.** Every rule carries its `id`,
  `reference` (each dialect's and all of them joined) and `reasoning` as
  `&'static str`; a trace is recorded only when
  asked for ([#357](https://github.com/jirikuncar/sqlty/issues/357)), so the
  published wheel supports it.
- **Allocation.** Choosing a rule is a `match` on the operator and a scan of a
  static slice; it allocates nothing. The analyzer around it allocates as
  before.
- **Build cost.** `serde` and `toml` are build dependencies of `sqlty-sql` (and
  dev dependencies, for the compiler tests); the code is generated as text, with
  no `quote` or `proc-macro2`.
