"""Write the inference rules of CockroachDB's built-in functions, read from CockroachDB itself.

    SQLTY_COCKROACHDB_DSN=postgresql://root@127.0.0.1:26257/defaultdb \\
        uv run --with psycopg python scripts/generate_cockroachdb_rules.py [--check]

Run it after `generate_function_catalog.py cockroachdb`. A function whose overloads in
`functions/cockroachdb.txt` all return one type sqlty knows gets a rule, unless PostgreSQL's
rules already name it with a result computed from the arguments, or with the same type.
A PostgreSQL rule of another fixed type is overridden: `length` gives `INT8` in CockroachDB.

Nullability: an aggregate (`pg_proc.prokind = 'a'`) is NULL over no rows; a function
`pg_proc` marks strict is NULL only for a NULL argument unless its name is one that may find
nothing (`MAY_FIND_NOTHING`); any other is nullable. Window functions are left to
PostgreSQL's rules.

Writes `rules/cockroachdb/catalog.inference.toml` and `tests/mdtest/cockroachdb/catalog.md`,
which asserts each rule.
"""

from __future__ import annotations

import argparse
import os
import re
import sys
from collections import defaultdict
from pathlib import Path
from typing import NamedTuple

from signatures import FunctionRule, function_rules, parameters, slots

ROOT = Path(__file__).resolve().parent.parent
RULES = ROOT / "rust" / "crates" / "sqlty-sql" / "rules"
OUTPUT = RULES / "cockroachdb" / "catalog.inference.toml"
MDTEST = ROOT / "tests" / "mdtest" / "cockroachdb" / "catalog.md"
CATALOG = ROOT / "rust" / "crates" / "sqlty-sql" / "functions" / "cockroachdb.txt"

TYPES = {
    "int": "BIGINT",
    "int4": "INT",
    "int2": "SMALLINT",
    "float": "DOUBLE",
    "float4": "FLOAT",
    "decimal": "DECIMAL",
    "string": "TEXT",
    "bytes": "VARBINARY",
    "bool": "BOOLEAN",
    "date": "DATE",
    "time": "TIME",
    "timetz": "TIMETZ",
    "timestamp": "TIMESTAMP",
    "timestamptz": "TIMESTAMPTZ",
    "interval": "INTERVAL",
    "uuid": "UUID",
    "jsonb": "JSONB",
    "inet": "INET",
    "oid": "OID",
}
PARSED = {
    "extract",
    "substring",
    "position",
    "overlay",
    "trim",
    "ceil",
    "ceiling",
    "floor",
    "current_user",
    "session_user",
}
NEVER_NULL = {"count_rows", "iserror"}
MAY_FIND_NOTHING = re.compile(
    r"extract|_path|position|nullif|lookup|find|^to_reg|^json|^jsonb|^array_|"
    r"current_setting|^pg_|^has_|^crdb_internal|^st_|_get_|^get_|^parse_|^try_"
)
NAME = re.compile(r"[a-z][a-z0-9_]*")


class Overload(NamedTuple):
    returns: str
    page: str
    parameters: tuple[str | None, ...]


class Rule(NamedTuple):
    name: str
    signature: str
    result: str
    nullability: str
    page: str
    arity: int


def result(returns: str) -> str | None:
    inner = re.fullmatch(r"(\w+)\[\]", returns)
    if inner:
        element = TYPES.get(inner.group(1))
        return f"ARRAY<{element}>" if element else None
    return TYPES.get(returns)


def postgres_rules() -> dict[str, list[FunctionRule]]:
    ruled: dict[str, list[FunctionRule]] = defaultdict(list)
    for directory in ("postgres", "common"):
        for path in (RULES / directory).glob("*.inference.toml"):
            for rule in function_rules(path):
                ruled[rule.name].append(rule)
    return ruled


def catalog() -> dict[str, list[Overload]]:
    found: dict[str, list[Overload]] = defaultdict(list)
    for line in CATALOG.read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        signature, page = line.split("\t")[:2]
        name, rest = signature.split("(", 1)
        params, returns = rest.rsplit(") -> ", 1)
        types = tuple(result(param.rsplit(": ", 1)[-1]) for param in params.split(", ") if param)
        found[name].append(Overload(returns.strip(), page, types))
    return found


def kinds(dsn: str) -> dict[str, tuple[str, bool]]:
    import psycopg  # noqa: PLC0415  # only the generator needs a server

    with psycopg.connect(dsn, autocommit=True) as con:
        rows = con.execute(
            "SELECT proname, max(prokind), bool_and(proisstrict) FROM pg_catalog.pg_proc GROUP BY 1"
        ).fetchall()
    return {name: (kind, strict) for name, kind, strict in rows}


def rules(dsn: str) -> list[Rule]:
    ruled = postgres_rules()
    known = kinds(dsn)
    out = []
    for name, overloads in sorted(catalog().items()):
        types = {result(overload.returns) for overload in overloads}
        kind, strict = known.get(name, ("f", False))
        if len(types) != 1 or None in types or name in PARSED or kind == "w":
            continue
        if not NAME.fullmatch(name):
            continue
        sql = types.pop()
        theirs = {rule.result for rule in ruled.get(name, [])}
        if theirs and (sql in theirs or any(t.startswith("@") for t in theirs)):
            continue
        nullability = {rule.nullability: None for rule in ruled.get(name, [])}
        match (kind, strict, len(nullability)):
            case _ if name in NEVER_NULL:
                null = "aggregate-non-null" if kind == "a" else "non-null"
            case ("a", _, _):
                null = next(iter(nullability), "aggregate")
            case (_, _, 1):
                null = next(iter(nullability))
            case (_, True, _) if not MAY_FIND_NOTHING.search(name):
                null = "strict"
            case _:
                null = "nullable"
        operands = slots([], parameters([overload.parameters for overload in overloads]))
        signature = f"{name.upper()}({operands}) -> {sql}"
        first = overloads[0]
        out.append(Rule(name, signature, sql, null, first.page, len(first.parameters)))
    return out


def toml(found: list[Rule]) -> str:
    lines = [
        "# CockroachDB 26.4 built-in functions, from crdb_internal.builtin_functions and pg_proc.",
        "# Generated by scripts/generate_cockroachdb_rules.py; do not edit.",
    ]
    for name, signature, sql, null, page, _ in found:
        lines += [
            "",
            "[[rule]]",
            f'id = "cockroachdb.catalog.{name.replace("_", "-")}"',
            f'signatures = ["{signature}"]',
            'dialects = ["cockroachdb"]',
            f'nullability = "{null}"',
            f'reference.cockroachdb = "CockroachDB v26.4 crdb_internal.builtin_functions: {name}"',
            'versions.cockroachdb = ">=0"',
            f'docs.cockroachdb = "{page}"',
            f'reasoning = "Every overload CockroachDB lists for {name} returns {sql}."',
        ]
    return "\n".join(lines) + "\n"


def mdtest(found: list[Rule]) -> str:
    out = [
        "# CockroachDB built-in functions",
        "",
        "Generated by `scripts/generate_cockroachdb_rules.py`; do not edit. A call of each",
        "function `rules/cockroachdb/catalog.inference.toml` types.",
        "",
        "```toml",
        "[tool.sqlty]",
        'dialect = "cockroachdb"',
        "```",
        "",
        "```sql",
    ]
    for rule in found:
        rule_id = f"cockroachdb.catalog.{rule.name.replace('_', '-')}"
        args = ", ".join(["NULL"] * rule.arity)
        out += [
            f"SELECT {rule.name}({args}) AS r",
            f"-- rules: r: {rule_id} / {rule_id}",
        ]
    return "\n".join([*out, "```"]) + "\n"


def generate(dsn: str) -> dict[Path, str]:
    found = rules(dsn)
    return {OUTPUT: toml(found), MDTEST: mdtest(found)}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--check", action="store_true", help="exit 1 if the files are out of date")
    check = parser.parse_args().check
    outputs = generate(os.environ["SQLTY_COCKROACHDB_DSN"])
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
    print(f"{outputs[OUTPUT].count('[[rule]]')} rules")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
