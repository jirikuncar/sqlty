"""Write the inference rules of DuckDB's built-in functions, read from DuckDB itself.

    uv run python scripts/generate_duckdb_rules.py            # rewrite the rules
    uv run python scripts/generate_duckdb_rules.py --check    # exit 1 if out of date

`make generate-duckdb-rules` runs it after a DuckDB upgrade; `tests/test_duckdb_types.py`
fails until then.

Every overload of `duckdb_functions()` is called with a typed `NULL` per argument, and its
result type is what DuckDB describes: the catalog's `return_type` is not always what binding
gives (`date_part('year', ts)` is a `BIGINT`, not the `DOUBLE` it lists). A generic parameter
(`T[]`, `ANY`, a macro's `l`) is called with each type of `PROBES`, and the result is the one
of a fixed type, an argument's type, its element type or a list of it that holds for all of
them. A function some hand-written rule already names is left to that rule, and so is one
whose overloads disagree on a result sqlty cannot tell apart.

Writes `rules/duckdb/catalog.inference.toml`, one rule per function and result, and
`tests/mdtest/duckdb/catalog.md`, which asserts each rule. Nullability is measured with
values, empty lists and lists of `NULL`: a scalar function that gives a value for them is
`strict` when each `NULL` argument alone gives `NULL`, `leading(k)` when only the first `k`
do and `non-null` when none does, unless its name is one that may find nothing (`try_*`, `*extract*`, ...). An aggregate is `non-null` when no
rows give a value, `rows` when a row of `NULL` does, `group` when a row of values does.
"""

from __future__ import annotations

import argparse
import itertools
import re
import sys
import tomllib
from collections import defaultdict
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import Path

import duckdb

from sqlty import core

ROOT = Path(__file__).resolve().parent.parent
RULES = ROOT / "rust" / "crates" / "sqlty-sql" / "rules"
OUTPUT = RULES / "duckdb" / "catalog.inference.toml"
MDTEST = ROOT / "tests" / "mdtest" / "duckdb" / "catalog.md"
CATALOG = ROOT / "rust" / "crates" / "sqlty-sql" / "functions" / "duckdb.txt"
COMPILER = RULES / "compile.rs"

NAME = re.compile(r"[a-z][a-z0-9_]*")
SKIPPED_NAME = re.compile(r"^(collate_|icu_collate_|__|pg_|st_|variant_|replace_type$)")
PARSED = {
    "substring",
    "substr",
    "position",
    "overlay",
    "trim",
    "extract",
    "ceil",
    "ceiling",
    "floor",
}
MAY_FIND_NOTHING = re.compile(
    r"^try_|extract|^json_|position|indexof|^nullif$|getvariable|current_setting|^union_"
)
GENERIC = re.compile(r"\b(T|K|V|ANY|STRUCT|TUPLE)\b")
SCALAR_PROBES = ("INTEGER", "BIGINT", "DOUBLE", "VARCHAR", "DATE")
PROBES = {
    "T": SCALAR_PROBES,
    "K": SCALAR_PROBES,
    "V": SCALAR_PROBES,
    "ANY": (
        *SCALAR_PROBES,
        "INTEGER[]",
        "VARCHAR[]",
        "INTEGER[3]",
        "MAP(VARCHAR, INTEGER)",
        "STRUCT(a INTEGER)",
    ),
    "STRUCT": ("STRUCT(a INTEGER)",),
    "TUPLE": ("ROW",),
}
MACRO_PARAMETERS = {
    "l": "T[]",
    "arr": "T[]",
    "e": "T",
    "el": "T",
    "map": "MAP(K, V)",
    "key": "K",
    "value": "V",
    "sep": "VARCHAR",
}
SAMPLES = {
    "BOOLEAN": "true",
    "DATE": "2024-01-02",
    "TIME": "10:00:00",
    "TIMESTAMP": "2024-01-02 10:00:00",
    "TIMESTAMP WITH TIME ZONE": "2024-01-02 10:00:00+00",
    "TIME WITH TIME ZONE": "10:00:00+00",
    "INTERVAL": "1 day",
    "VARCHAR": "a",
    "BLOB": "a",
    "UUID": "00000000-0000-0000-0000-000000000001",
    "BIT": "101",
}
NUMBERS = {
    "TINYINT",
    "SMALLINT",
    "INTEGER",
    "BIGINT",
    "HUGEINT",
    "UTINYINT",
    "USMALLINT",
    "UINTEGER",
    "UBIGINT",
    "UHUGEINT",
    "FLOAT",
    "DOUBLE",
    "DECIMAL",
}
FAMILIES = {
    "INTEGER_FAMILY": ("@integer", "@unsigned", "INT128", "UINT128"),
    "FLOAT_FAMILY": ("FLOAT", "DOUBLE", "REAL"),
    "TEXT_FAMILY": ("@text",),
    "ANY": ("@known",),
}


@dataclass(frozen=True)
class Overload:
    name: str
    kind: str
    params: tuple[str, ...]

    def generic(self) -> bool:
        return any(GENERIC.search(p) for p in self.params)

    def bound(self) -> list[Overload]:
        names = sorted({name for p in self.params for name in GENERIC.findall(p)})
        calls = []
        for types in itertools.product(*(PROBES[name] for name in names)):
            to = dict(zip(names, types, strict=True))
            for rest in (to, {**to, "ANY": "BIGINT"}, {**to, "ANY": "DOUBLE"}):
                params = tuple(_bind(p, rest if at else to) for at, p in enumerate(self.params))
                calls += [
                    params,
                    tuple(_sized(p, q) for p, q in zip(self.params, params, strict=True)),
                ]
        return [Overload(self.name, self.kind, params) for params in dict.fromkeys(calls)]


def _bind(param: str, to: dict[str, str]) -> str:
    return GENERIC.sub(lambda name: to[name[1]], param)


def _sized(param: str, bound: str) -> str:
    if param == "T[][]":
        return f"{bound[:-4]}[3][]"
    return f"{bound[:-2]}[3]" if param in ("T[]", "ANY[]") else bound


def sql_types() -> set[str]:
    block = COMPILER.read_text().split("const SQL_TYPES", 1)[1].split("];", 1)[0]
    return set(re.findall(r'"([A-Z0-9]+)"', block)) - {"ARRAY"}


def ruled_names() -> set[str]:
    names: set[str] = set()
    for path in RULES.rglob("*.inference.toml"):
        if path == OUTPUT or path.parent.name not in ("common", "duckdb"):
            continue
        for table in tomllib.loads(path.read_text()).get("function", []):
            names.update(
                n.lower() for n in [table.get("function"), *table.get("functions", [])] if n
            )
    return names


def canonical(duckdb_type: str, known: set[str]) -> str | None:
    columns = core.analyze_select(
        "SELECT c FROM z", dialect="duckdb", schema_sql=f"CREATE TABLE z (c {duckdb_type} NOT NULL)"
    )
    if not columns or columns[0].python_type is None or columns[0].sql_type is None:
        return None
    sql = re.sub(r"\(.*\)$", "", columns[0].sql_type)
    inner = re.fullmatch(r"ARRAY<(\w+)>", sql)
    if inner and inner.group(1) in known:
        return sql
    return sql if sql in known else None


def element(duckdb_type: str) -> str | None:
    item = re.fullmatch(r"(.+)\[\d*\]", duckdb_type)
    return item[1] if item else None


def computed(kind: str, params: tuple[str, ...]) -> str | None:
    found = re.fullmatch(r"@([a-z-]+)\((\d)\)", kind)
    if not found or int(found[2]) >= len(params):
        return None
    param = params[int(found[2])]
    item = element(param)
    return {
        "argument-type": param,
        "item": item,
        "list": item and f"{item}[]",
        "flat": item and element(item) and f"{element(item)}[]",
        "array": f"{param}[]",
    }[found[1]]


def generic_result(described: dict[Overload, str], known: set[str]) -> str | None:
    fixed = set(described.values())
    if not fixed:
        return None
    if len(fixed) == 1:
        return canonical(fixed.pop(), known)
    kinds = [
        f"@{kind}({k})"
        for k in (0, 1)
        for kind in ("argument-type", "list", "item", "flat", "array")
    ]
    return next(
        (
            kind
            for kind in kinds
            if all(computed(kind, call.params) == result for call, result in described.items())
        ),
        None,
    )


def family(duckdb_type: str, known: set[str]) -> str | None:
    if duckdb_type in ("T", "ANY"):
        return "ANY"
    if GENERIC.search(duckdb_type):
        return "ARRAY" if duckdb_type.endswith("[]") else None
    base = re.sub(r"\(.*\)$", "", duckdb_type)
    if base in NUMBERS - {"FLOAT", "DOUBLE", "DECIMAL"}:
        return "INTEGER_FAMILY"
    if base in ("FLOAT", "DOUBLE"):
        return "FLOAT_FAMILY"
    if base == "VARCHAR":
        return "TEXT_FAMILY"
    sql = canonical(duckdb_type, known)
    return "ARRAY" if sql and sql.startswith("ARRAY<") else sql


def literal(duckdb_type: str) -> str | None:
    base = re.sub(r"\(.*\)$", "", duckdb_type)
    if base in NUMBERS:
        return f"CAST(1 AS {duckdb_type})"
    if base in SAMPLES:
        return f"CAST('{SAMPLES[base]}' AS {duckdb_type})"
    return nested_literal(duckdb_type)


def nested_literal(duckdb_type: str) -> str | None:
    item = element(duckdb_type)
    if item is not None:
        value = literal(item)
        size = duckdb_type[len(item) + 1 : -1]
        return value and f"CAST([{', '.join([value] * int(size or 1))}] AS {duckdb_type})"
    entry = re.fullmatch(r"MAP\((\w+), (\w+)\)", duckdb_type)
    if entry:
        return f"MAP {{{literal(entry[1])}: {literal(entry[2])}}}"
    return {
        "STRUCT(a INTEGER)": "{'a': CAST(1 AS INTEGER)}",
        "ROW": "row(CAST(1 AS INTEGER), CAST('a' AS VARCHAR))",
    }.get(duckdb_type)


def samples(duckdb_type: str) -> list[str | None]:
    if not duckdb_type.endswith("[]"):
        return [literal(duckdb_type)]
    return [literal(duckdb_type), f"CAST([] AS {duckdb_type})", f"CAST([NULL] AS {duckdb_type})"]


def describe(conn: duckdb.DuckDBPyConnection, query: str) -> str | None:
    try:
        return str(conn.execute(f"DESCRIBE {query}").fetchall()[0][1])
    except duckdb.Error:
        return None


def value(conn: duckdb.DuckDBPyConnection, query: str) -> tuple[bool, object]:
    try:
        return True, conn.execute(query).fetchall()[0][0]
    except duckdb.Error:
        return False, None


def overloads(conn: duckdb.DuckDBPyConnection, skip: set[str]) -> list[Overload]:
    rows = conn.execute(
        """
        SELECT DISTINCT function_name, function_type,
            CASE WHEN varargs IS NULL THEN parameter_types ELSE list_append(parameter_types, varargs) END
        FROM duckdb_functions()
        WHERE function_type IN ('scalar', 'aggregate') AND schema_name = 'main'
          AND (parameters = [] OR NOT has_side_effects AND stability <> 'VOLATILE')
        ORDER BY 1, 3
        """
    ).fetchall()
    macros = conn.execute(
        """
        SELECT DISTINCT function_name, function_type, parameters FROM duckdb_functions()
        WHERE function_type = 'macro' AND schema_name = 'main' ORDER BY 1, 3
        """
    ).fetchall()
    rows += [
        (name, kind, [MACRO_PARAMETERS[p] for p in params])
        for name, kind, params in macros
        if all(p in MACRO_PARAMETERS for p in params)
    ]
    return [
        Overload(name, kind, tuple(params))
        for name, kind, params in rows
        if NAME.fullmatch(name) and not SKIPPED_NAME.match(name) and name not in skip | PARSED
    ]


@dataclass
class Rule:
    name: str
    result: str
    nullability: str
    keys: list[tuple[str, ...]]
    by: int
    example: str


@dataclass(frozen=True)
class Typed:
    overload: Overload
    result: str | None
    calls: tuple[Overload, ...]


def typed_overload(conn: duckdb.DuckDBPyConnection, overload: Overload, known: set[str]) -> Typed:
    readable = overload.generic() or all(
        canonical(p, known) or family(p, known) for p in overload.params
    )
    described = {
        call: result
        for call in (overload.bound() if readable else [])
        if (result := describe(conn, f"SELECT {_call(call, _null)}"))
    }
    return Typed(overload, generic_result(described, known), tuple(described))


def covered(typed: Typed, others: list[Typed]) -> bool:
    return not typed.overload.generic() and any(
        other.overload.params[:1] == ("ANY",)
        and other.result is not None
        and typed.result
        == re.sub(r"\(.*\)$", "", computed(other.result, typed.overload.params) or "")
        for other in others
    )


def rules(conn: duckdb.DuckDBPyConnection) -> tuple[list[Rule], list[str]]:
    known = sql_types()
    by_name: dict[str, list[Typed]] = defaultdict(list)
    for overload in overloads(conn, ruled_names()):
        by_name[overload.name].append(typed_overload(conn, overload, known))
    out: list[Rule] = []
    dropped: list[str] = []
    for name, typed in sorted(by_name.items()):
        if all(each.result is None for each in typed):
            continue
        groups = grouped([each for each in typed if not covered(each, typed)], known)
        if groups is None:
            dropped.append(name)
            continue
        by, keyed = groups
        merged: dict[tuple[str, str, tuple[str, ...]], Rule] = {}
        for key, same in keyed.items():
            result = str(same[0].result)
            nullability = _nullability(conn, [call for each in same for call in each.calls])
            rule = merged.setdefault(
                (result, nullability, key if by == 2 else ()),
                Rule(name, result, nullability, [], by, _example_call(same[-1].calls[0])),
            )
            rule.keys.append(key)
        out.extend(merged.values())
    return out, dropped


def grouped(
    typed: list[Typed], known: set[str]
) -> tuple[int, dict[tuple[str, ...], list[Typed]]] | None:
    for by in (0, 1, 2):
        keyed: dict[tuple[str, ...], list[Typed]] = defaultdict(list)
        for each in typed:
            keyed[_key(each.overload.params, by, known)].append(each)
        if all(len({each.result for each in same}) == 1 for same in keyed.values()):
            readable = {
                key: same
                for key, same in keyed.items()
                if same[0].result is not None
                and not any(k.startswith("?") for k in key)
                and (len(keyed) == 1 or "ANY" not in key)
            }
            return (by, readable) if readable else None
    return None


def _key(params: tuple[str, ...], by: int, known: set[str]) -> tuple[str, ...]:
    present = tuple(family(p, known) or f"?{p}" for p in params[:by])
    return present + ("?absent",) * (by - len(present))


def _null(duckdb_type: str) -> str:
    if duckdb_type == "ROW":
        return f"CASE WHEN false THEN {literal(duckdb_type)} END"
    return f"CAST(NULL AS {duckdb_type})"


def _call(overload: Overload, render) -> str:
    return f"{overload.name}({', '.join(render(p) for p in overload.params)})"


def _example_call(call: Overload) -> str:
    return _call(call, lambda p: literal(p) or _null(p))


def _nullability(conn: duckdb.DuckDBPyConnection, calls: list[Overload]) -> str:
    measure = _of_aggregate if calls[0].kind == "aggregate" else _of_scalar
    measured = {call: measure(conn, call) for call in calls}
    found = set(measured.values()) - {None}
    alone = all(len(call.params) == 1 for call, nulls in measured.items() if nulls == "strict")
    if alone and found == {"strict", "leading(1)"}:
        return "leading(1)"
    return str(found.pop()) if len(found) == 1 else "nullable"


def _of_aggregate(conn: duckdb.DuckDBPyConnection, call: Overload) -> str | None:
    nulls = f"SELECT {_call(call, _null)}"
    if value(conn, f"{nulls} FROM range(0)")[1] is not None:
        return "non-null"
    if value(conn, nulls)[1] is not None:
        return "rows"
    return {True: "group", False: "nullable", None: None}[_gives_value(conn, call)]


def _of_scalar(conn: duckdb.DuckDBPyConnection, call: Overload) -> str | None:
    valued = _gives_value(conn, call)
    if valued is None:
        return None
    if not valued or MAY_FIND_NOTHING.search(call.name):
        return "nullable"
    given = [
        _has_value(
            conn,
            call.name,
            [_null(p) if i == at else literal(p) for i, p in enumerate(call.params)],
        )
        for at in range(len(call.params))
    ]
    leading = len(list(itertools.takewhile(lambda has_value: has_value is False, given)))
    if False in given[leading:]:
        return "strict" if True not in given else "nullable"
    if not leading:
        nulls = [_null(p) for p in call.params]
        return "nullable" if _has_value(conn, call.name, nulls) is False else "non-null"
    return f"leading({leading})" if True in given else "strict"


def _gives_value(conn: duckdb.DuckDBPyConnection, call: Overload) -> bool | None:
    given = {
        _has_value(conn, call.name, args)
        for args in itertools.product(*(samples(p) for p in call.params))
        if None not in args
    }
    return None if given <= {None} else False not in given


def _has_value(
    conn: duckdb.DuckDBPyConnection, name: str, args: Iterable[str | None]
) -> bool | None:
    ran, result = value(conn, f"SELECT {name}({', '.join(map(str, args))})")
    return result is not None if ran else None


def predicate(key: str) -> list[str]:
    return list(FAMILIES.get(key, (key,)))


def catalog_pages() -> dict[str, str]:
    pages: dict[str, str] = {}
    for line in CATALOG.read_text().splitlines():
        if line and not line.startswith("#"):
            signature, page = line.split("\t")[:2]
            pages.setdefault(signature.split("(", 1)[0].upper(), page)
    return pages


def toml(rules: list[Rule], version: str) -> str:
    pages = catalog_pages()
    lines = [
        f"# DuckDB {version} built-in functions, as `duckdb_functions()` lists them and DuckDB types",
        "# their calls. Generated by scripts/generate_duckdb_rules.py; do not edit.",
    ]
    counts: dict[str, int] = defaultdict(int)
    for rule in rules:
        counts[rule.name] += 1
        suffix = f"-{counts[rule.name]}" if counts[rule.name] > 1 else ""
        lines += [
            "",
            "[[function]]",
            f'id = "duckdb.catalog.{rule.name.replace("_", "-")}{suffix}"',
            f'function = "{rule.name.upper()}"',
            'dialects = ["duckdb"]',
        ]
        if rule.by == 1:
            args = sorted({t for key in rule.keys for t in predicate(key[0])})
            lines.append(f"argument = {_list(args)}")
        elif rule.by == 2:
            if len(rule.keys) > 1:
                raise ValueError(f"{rule.name}: several argument pairs give {rule.result}")
            first, second = rule.keys[0]
            lines.append(f"arguments = [{_list(predicate(first))}, {_list(predicate(second))}]")
        lines += [
            f'type = "{rule.result}"',
            f'nullability = "{rule.nullability}"',
            f'reference.duckdb = "DuckDB {version} duckdb_functions(): {rule.name}"',
            'versions.duckdb = ">=0"',
            f'docs.duckdb = "{pages[rule.name.upper()]}"',
            f'reasoning = "DuckDB describes {_example(rule)} as {_result_text(rule.result)}."',
        ]
    return "\n".join(lines) + "\n"


def _result_text(result: str) -> str:
    kind = re.fullmatch(r"@([a-z-]+)\((\d)\)", result)
    if not kind:
        return result
    argument = ("the first argument", "the second argument")[int(kind[2])]
    return {
        "argument-type": f"the type of {argument}",
        "item": f"the element type of {argument}",
        "list": f"a list of the elements of {argument}",
        "array": f"a list of the type of {argument}",
        "flat": f"a list of what the lists in {argument} hold",
    }[kind[1]]


def _example(rule: Rule) -> str:
    return rule.example.replace('"', "'")


def _list(items: list[str]) -> str:
    return "[" + ", ".join(f'"{item}"' for item in items) + "]"


def mdtest(rules: list[Rule]) -> str:
    out = [
        "# DuckDB built-in functions",
        "",
        "Generated by `scripts/generate_duckdb_rules.py`; do not edit. A call of each",
        "function `rules/duckdb/catalog.inference.toml` types.",
        "",
        "```toml",
        "[tool.sqlty]",
        'dialect = "duckdb"',
        "```",
    ]
    counts: dict[str, int] = defaultdict(int)
    for rule in rules:
        counts[rule.name] += 1
        suffix = f"-{counts[rule.name]}" if counts[rule.name] > 1 else ""
        rule_id = f"duckdb.catalog.{rule.name.replace('_', '-')}{suffix}"
        out += [
            "",
            "```sql",
            f"SELECT {rule.example} AS r",
            f"-- rules: r: {rule_id} / {rule_id}",
            "```",
        ]
    return "\n".join(out) + "\n"


def generate() -> tuple[dict[Path, str], list[str]]:
    found, dropped = rules(duckdb.connect())
    return {OUTPUT: toml(found, duckdb.__version__), MDTEST: mdtest(found)}, dropped


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--check", action="store_true", help="exit 1 if the files are out of date")
    check = parser.parse_args().check
    outputs, dropped = generate()
    if check:
        stale = [
            path for path, text in outputs.items() if not path.exists() or path.read_text() != text
        ]
        for path in stale:
            print(f"{path.relative_to(ROOT)} is out of date", file=sys.stderr)
        return 1 if stale else 0
    for path, text in outputs.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    rules_written = outputs[OUTPUT].count("[[function]]")
    print(
        f"{rules_written} rules; left out, overloads sqlty cannot tell apart: {', '.join(dropped)}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
