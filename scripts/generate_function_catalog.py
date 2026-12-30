"""Write the signatures of each dialect's built-in functions, read from its documentation.

    uv run python scripts/generate_function_catalog.py postgres
    uv run --with duckdb==2.0.0 python scripts/generate_function_catalog.py duckdb
    SQLTY_MYSQL_DSN=mysql://root@127.0.0.1:3306/ \
        uv run --with pymysql python scripts/generate_function_catalog.py mysql
    SQLTY_MARIADB_DSN=mysql://root@127.0.0.1:3307/ \
        uv run --with pymysql python scripts/generate_function_catalog.py mariadb
    SQLTY_COCKROACHDB_DSN=postgresql://root@127.0.0.1:26257/defaultdb \
        uv run --with psycopg python scripts/generate_function_catalog.py cockroachdb
    uv run python scripts/generate_function_catalog.py sqlite

Writes `rust/crates/sqlty-sql/functions/<dialect>.txt`, one overload per line:

    left(string: text, n: integer) -> text	functions-string.html#FUNCTIONS-STRING-OTHER

A parameter is `name: type`, or `type` when the documentation names none; `[, ...]` holds
optional parameters and `...` repeats the parameter before it. Overloads keep the order
of the documentation. After the tab, the page of
the documentation, relative to the `# docs:` URL of the header. `build.rs` compiles the
files into `sqlty_sql::signatures`.

PostgreSQL: the function tables of `doc/src/sgml/func/` at the tag of the newest release. A signature written with keywords (`substring(s FROM n)`, `trim(BOTH ...)`)
is SQL syntax, not a call, and is left out. The statistics functions come from the tables of
`doc/src/sgml/monitoring.sgml`. No table lists the other `pg_stat_*` functions, nor the input,
output and send functions of the built-in types (`uuid_send`), so `pg_proc.dat` gives them; a
function that takes or returns `internal` (`uuid_recv`) is left out, as no query can call it.
The page of a type's function is `POSTGRES_IO_PAGE`. A function whose name `pg_proc.dat` of
PostgreSQL 14 lacks gets a third field after a tab: the first release whose `pg_proc.dat`
has it.

`postgres-volatility.txt` lists every `proname` of that tag's `pg_proc.dat`, followed by `*`
when every overload is VOLATILE, or by the argument counts whose overloads all are.

DuckDB: `duckdb_functions()` of the version the rules cite, with an overload per arity, and
`varargs` as optional repeated arguments, `[, type, ...]`. More than four overloads with the
same parameter names are written as one, `ANY` where their types differ. A macro's untyped
parameter is `ANY`. A table function returns `TABLE`; `duckdb_functions()` lists the parameters
it takes by name (`read_csv(path, header = true)`) after the positional ones, so only as many
are written as DuckDB binds positionally.
The page is the documentation page of the function's first category, or of its kind.

MariaDB: the functions the help tables (`mysql.help_topic`) of a MariaDB 12.3 server name a
page for, with the forms of the `Syntax` section of that page in MariaDB's documentation
repository (`MARIADB_SOURCE`), read as MySQL's are, and those `MARIADB_FORMS` adds where a
page gives none; a name the server reports as no function (1305), without arguments and with NULLs, is left out, and so are the
keywords of syntax written like a call (`MATCH ... AGAINST`, `CONVERT(... USING ...)`) and
forms whose brackets do not balance.

CockroachDB: each overload `crdb_internal.builtin_functions` of a CockroachDB 26.4 server
lists in `pg_catalog`, as it writes it, with CockroachDB's type names (`string`, `int`). The
page is the section of `functions-and-operators` for the function's category, or the
aggregate or window section for a function `pg_proc` lists as one. `COCKROACHDB_FORMS` adds
the calls CockroachDB reads as syntax, not as built-ins (`coalesce`, `nullif`, `row`).

MySQL: the syntax that the help tables (`mysql.help_topic`) of a MySQL 8.4 server give for
each function, which the documentation's pages are generated with too; it names parameters
but no types and no result. A form with keywords (`CAST(expr AS type)`, `COUNT(DISTINCT ...)`)
is left out, an optional part with keywords (`[USING charset_name]`) and `[DISTINCT]` dropped.

SQLite: the forms that the pages of core, aggregate, date and time, math, window and JSON
functions give, which name parameters but no types and no result, and the two the pages give
in prose (`SQLITE_PROSE`). A list ending in `...` repeats its last parameter. Where
`PRAGMA function_list` of the `sqlite3` module's SQLite registers a function with fewer
arguments than its shortest form, that form's other arguments are optional, so `char()` and
`date()` pass. `json_each` and `json_tree` return `TABLE`, as does `pragma_<name>` for each
pragma of `PRAGMA pragma_list` that SQLite reads as a table, with the arguments it takes.
A core function `SQLITE_SINCE` names gets the release that added it, from SQLite's release
notes (https://www.sqlite.org/changes.html); functions of extensions and of the CLI are left
out.
"""

from __future__ import annotations

import argparse
import html
import os
import re
import sqlite3
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "rust" / "crates" / "sqlty-sql" / "functions"

POSTGRES_TAG = "REL_19_0"
POSTGRES_SOURCE = f"https://raw.githubusercontent.com/postgres/postgres/{POSTGRES_TAG}/doc/src/sgml/func/func.sgml"
POSTGRES_MONITORING = f"https://raw.githubusercontent.com/postgres/postgres/{POSTGRES_TAG}/doc/src/sgml/monitoring.sgml"
POSTGRES_CATALOG = "https://raw.githubusercontent.com/postgres/postgres/{}/src/include/catalog/"
POSTGRES_STATISTICS_PAGE = "monitoring-stats.html#MONITORING-STATS-FUNCS-TABLE"
POSTGRES_IO_PAGE = "xtypes.html"
POSTGRES_IO = re.compile(r"typ(?:input|output|send) => '(\w+)'")
POSTGRES_GENERIC_IO = {"domain_in", "enum_in", "enum_out", "enum_send"}
POSTGRES_TYPES = {
    "bool": "boolean",
    "bpchar": "character",
    "char": '"char"',
    "float4": "real",
    "float8": "double precision",
    "int2": "smallint",
    "int4": "integer",
    "int8": "bigint",
    "timestamptz": "timestamp with time zone",
    "timetz": "time with time zone",
    "varbit": "bit varying",
    "varchar": "character varying",
}
PG_PROC_FIELD = re.compile(r"(\w+) => '((?:[^'\\]|\\.)*)'")
POSTGRES_DOCS = "https://www.postgresql.org/docs/19/"
POSTGRES_RELEASES = {
    14: "REL_14_0",
    15: "REL_15_0",
    16: "REL_16_0",
    17: "REL_17_0",
    18: "REL_18_0",
    19: POSTGRES_TAG,
}
NULL_TREATMENT = re.compile(r"\s*<optional>\s*<parameter>null treatment</parameter>\s*</optional>")
ORDER_BY = re.compile(r"\s*<literal>ORDER BY</literal>\s*<literal>input_sort_columns</literal>")
POSTGRES_SYNOPSES = {
    "coalesce(value: anyelement, ...) -> anyelement": "#FUNCTIONS-COALESCE-NVL-IFNULL",
    "nullif(value1: anyelement, value2: anyelement) -> anyelement": "#FUNCTIONS-NULLIF",
    "greatest(value: anyelement, ...) -> anyelement": "#FUNCTIONS-GREATEST-LEAST",
    "least(value: anyelement, ...) -> anyelement": "#FUNCTIONS-GREATEST-LEAST",
}
POSTGRES_AGGREGATES = {
    "any_value(anyelement) -> anyelement",
    "max(anyelement) -> anyelement",
    "min(anyelement) -> anyelement",
}
POSTGRES_PG_PROC = {
    "json_build_array() -> json": "functions-json.html#FUNCTIONS-JSON-CREATION-TABLE",
    "json_build_object() -> json": "functions-json.html#FUNCTIONS-JSON-CREATION-TABLE",
    "jsonb_build_array() -> jsonb": "functions-json.html#FUNCTIONS-JSON-CREATION-TABLE",
    "jsonb_build_object() -> jsonb": "functions-json.html#FUNCTIONS-JSON-CREATION-TABLE",
    "json_populate_record(base: anyelement, from_json: json, use_json_as_text: boolean) -> anyelement": "functions-json.html#FUNCTIONS-JSON-PROCESSING-TABLE",
    "json_populate_recordset(base: anyelement, from_json: json, use_json_as_text: boolean) -> setof anyelement": "functions-json.html#FUNCTIONS-JSON-PROCESSING-TABLE",
    "pg_logical_slot_get_changes(slot_name: name, upto_lsn: pg_lsn, upto_nchanges: integer) -> setof record(lsn pg_lsn, xid xid, data text)": "functions-admin.html#FUNCTIONS-REPLICATION-TABLE",
    "pg_logical_slot_get_binary_changes(slot_name: name, upto_lsn: pg_lsn, upto_nchanges: integer) -> setof record(lsn pg_lsn, xid xid, data bytea)": "functions-admin.html#FUNCTIONS-REPLICATION-TABLE",
    "pg_logical_slot_peek_changes(slot_name: name, upto_lsn: pg_lsn, upto_nchanges: integer) -> setof record(lsn pg_lsn, xid xid, data text)": "functions-admin.html#FUNCTIONS-REPLICATION-TABLE",
    "pg_logical_slot_peek_binary_changes(slot_name: name, upto_lsn: pg_lsn, upto_nchanges: integer) -> setof record(lsn pg_lsn, xid xid, data bytea)": "functions-admin.html#FUNCTIONS-REPLICATION-TABLE",
}
DEFAULT = re.compile(r"\s*<literal>DEFAULT</literal>\s*<literal>[^<]*</literal>")


def text(markup: str) -> str:
    return html.unescape(re.sub(r"<[^>]+>", "", markup)).strip()


def optional_defaults(params: str) -> str:
    parts = params.split(",")
    defaults = [i for i, part in enumerate(parts) if DEFAULT.search(part)]
    if not defaults or "[" in params or "<optional>" in params:
        return DEFAULT.sub("", params)
    first = defaults[0]
    rest = "".join(f"<optional>{',' if i else ''}{DEFAULT.sub('', parts[i])}" for i in defaults)
    return ",".join(parts[:first]) + rest + "</optional>" * len(defaults)


def postgres_signature(markup: str) -> str | None:
    markup = re.sub(r"<indexterm.*?</indexterm>", "", markup, flags=re.S)
    markup = re.sub(r"\s+", " ", NULL_TREATMENT.sub("", markup)).strip()
    found = re.match(r"<function>(\w+)</function> \((.*?)\) <returnvalue>(.*)$", markup)
    if not found:
        return None
    name, params, result = found.groups()
    params = optional_defaults(ORDER_BY.sub("", params))
    params = params.replace("<optional>", "[").replace("</optional>", "]")
    for literal in re.findall(r"<literal>([^<]*)</literal>", params):
        if literal not in ("VARIADIC", "*"):
            return None
    params = re.sub(r"<literal>VARIADIC</literal>\s*", "VARIADIC ", params)
    params = params.replace("<literal>*</literal>", "*")
    params = re.sub(
        r"<parameter>([^<]+)</parameter>\s*<(type|replaceable)>([^<]+)</\2>", r"\1: \3", params
    )
    params = re.sub(r"<(type|replaceable)>([^<]+)</\1>", r"\2", params)
    if any(c in params for c in "<{("):
        return None
    params = re.sub(r"\s*\[\s*,?\s*\.\.\.\s*\]", ", ...", params)
    params = re.sub(r"\s*\[\s*,\s*", "[, ", params)
    params = re.sub(r"\s*\[\s*", "[", params)
    params = re.sub(r"\s*\]", "]", params)
    params = re.sub(r"\s*,\s*", ", ", params).strip()
    params = params.replace("[, , ...]", ", ...").replace("[, ...]", ", ...")
    result = text(result.split("</returnvalue>", 1)[0] + result.split("</returnvalue>", 1)[1])
    result = re.sub(r"\s+", " ", result).replace(" ( ", "(").replace(" )", ")")
    result = result.replace(" [, ... ]", "[, ...]")
    if not result or "same as" in result or "see text" in params:
        return None
    return f"{name.lower()}({params}) -> {result}"


def fetch(url: str) -> str:
    with urllib.request.urlopen(url) as response:
        return response.read().decode()


def postgres() -> list[str]:
    source = re.sub(
        r"&(func-[\w-]+);",
        lambda entity: fetch(urllib.parse.urljoin(POSTGRES_SOURCE, f"{entity[1]}.sgml")),
        fetch(POSTGRES_SOURCE),
    ) + fetch(POSTGRES_MONITORING)
    lines: dict[str, str] = {}
    page = anchor = ""
    for token in re.finditer(
        r'<sect1 id="([^"]+)"|<table id="([^"]+)"|<para role="func_signature">(.*?)</para>',
        source,
        re.S,
    ):
        match token.groups():
            case (str(sect1), _, _):
                page, anchor = f"{sect1}.html", ""
            case (_, str(table), _):
                anchor = f"#{table.upper()}"
            case (_, _, str(signature)) if signature and (line := postgres_signature(signature)):
                lines.setdefault(line, f"{page}{anchor}")
    for line, anchor in POSTGRES_SYNOPSES.items():
        lines[line] = f"functions-conditional.html{anchor}"
    for line in POSTGRES_AGGREGATES:
        lines[line] = "functions-aggregate.html#FUNCTIONS-AGGREGATE-TABLE"
    lines.update(POSTGRES_PG_PROC)
    documented = {line.split("(", 1)[0] for line in lines}
    lines.update(postgres_undocumented(documented))
    since = postgres_since()
    return [
        f"{line}\t{doc}" + (f"\t{since[name]}" if (name := line.split("(", 1)[0]) in since else "")
        for line, doc in lines.items()
    ]


def pg_proc(tag: str) -> list[dict[str, str]]:
    source = fetch(POSTGRES_CATALOG.format(tag) + "pg_proc.dat")
    entries = re.findall(r"\{ (oid => .*?) \}", source, re.S)
    return [dict(PG_PROC_FIELD.findall(entry)) for entry in entries]


def postgres_undocumented(documented: set[str]) -> dict[str, str]:
    types = fetch(POSTGRES_CATALOG.format(POSTGRES_TAG) + "pg_type.dat")
    io = POSTGRES_GENERIC_IO.union(POSTGRES_IO.findall(types))
    lines: dict[str, str] = {}
    for entry in pg_proc(POSTGRES_TAG):
        name = entry["proname"]
        params, returns = entry["proargtypes"].split(), entry["prorettype"]
        if name in documented or "internal" in (*params, returns):
            continue
        if name in io:
            page = POSTGRES_IO_PAGE
        elif name.startswith("pg_stat_"):
            page = POSTGRES_STATISTICS_PAGE
        else:
            continue
        written = ", ".join(POSTGRES_TYPES.get(param, param) for param in params)
        kind = "setof " if entry.get("proretset") == "t" else ""
        lines[f"{name}({written}) -> {kind}{POSTGRES_TYPES.get(returns, returns)}"] = page
    return lines


def postgres_volatility() -> str:
    arities: dict[str, dict[int, set[bool]]] = {}
    for entry in pg_proc(POSTGRES_TAG):
        volatile = entry.get("provolatile") == "v"
        count = len(entry["proargtypes"].split())
        arities.setdefault(entry["proname"].lower(), {}).setdefault(count, set()).add(volatile)
    lines = [
        f"# Volatility of the functions of {POSTGRES_CATALOG.format(POSTGRES_TAG)}pg_proc.dat.",
        "# Generated by scripts/generate_function_catalog.py; do not edit.",
    ]
    for name, by_count in sorted(arities.items()):
        volatile = [count for count, kinds in sorted(by_count.items()) if kinds == {True}]
        if len(volatile) == len(by_count):
            lines.append(f"{name}\t*")
        elif volatile:
            lines.append(f"{name}\t{','.join(map(str, volatile))}")
        else:
            lines.append(name)
    return "\n".join(lines) + "\n"


def postgres_since() -> dict[str, int]:
    since: dict[str, int] = {}
    for release, tag in POSTGRES_RELEASES.items():
        for entry in pg_proc(tag):
            since.setdefault(entry["proname"].lower(), release)
    return {name: release for name, release in since.items() if release > min(POSTGRES_RELEASES)}


DUCKDB_VERSION = "2.0.0"
DUCKDB_DOCS = "https://duckdb.org/docs/2.0/sql/functions/"
DUCKDB_SOURCE = f"duckdb_functions() of DuckDB {DUCKDB_VERSION}"
DUCKDB_PAGES = {
    "aggregate": "aggregates",
    "array": "array",
    "bitstring": "bitstring",
    "blob": "blob",
    "date": "date",
    "geometry": "geometry",
    "lambda": "lambda",
    "list": "list",
    "numeric": "numeric",
    "regex": "regular_expressions",
    "string": "text",
    "text_similarity": "text",
    "timestamp": "timestamp",
    "variant": "variant",
    "window": "window_functions",
}
DUCKDB_KINDS = ("scalar", "aggregate", "window", "macro", "table", "table_macro")
DUCKDB_OVERLOADS = 4
DUCKDB_NAME = re.compile(r"[a-z][a-z0-9_]*")
DUCKDB_NO_MATCH = ("No function matches", "does not support the supplied arguments")


def duckdb_positional(con: Any, name: str, types: list[str]) -> int:
    import duckdb  # noqa: PLC0415

    def binds(count: int) -> bool:
        args = ", ".join("NULL" if "ANY" in t else f"CAST(NULL AS {t})" for t in types[:count])
        try:
            con.execute(f"DESCRIBE SELECT * FROM {name}({args})")
        except duckdb.Error as error:
            return not any(message in str(error) for message in DUCKDB_NO_MATCH)
        return True

    return max((count for count in range(len(types) + 1) if binds(count)), default=len(types))


def duckdb_required(con: Any, call: str, count: int, taken: set[int]) -> int:
    import duckdb  # noqa: PLC0415

    required = count
    for fewer in range(count - 1, -1, -1):
        if fewer in taken:
            break
        try:
            con.execute(f"PREPARE probe AS SELECT {call.format(', '.join(['NULL'] * fewer))}")
        except duckdb.Error as error:
            if isinstance(error, duckdb.ParserException) or any(
                message in str(error) for message in DUCKDB_NO_MATCH
            ):
                break
        required = fewer
    return required


def duckdb_optional(params: list[str], required: int) -> str:
    text = ", ".join(params[:required])
    for i, param in enumerate(params[required:]):
        text += f"[{', ' if required or i else ''}{param}"
    return text + "]" * (len(params) - required)


def duckdb_catalog() -> list[str]:
    import duckdb  # noqa: PLC0415  # only this dialect needs it

    if duckdb.__version__ != DUCKDB_VERSION:
        raise SystemExit(f"DuckDB {DUCKDB_VERSION} expected, found {duckdb.__version__}")
    con = duckdb.connect()
    rows = con.execute(
        """
        SELECT function_name, function_type, parameters, parameter_types, varargs, return_type,
            categories
        FROM duckdb_functions()
        WHERE schema_name IN ('main', 'pg_catalog') AND function_type IN ?
        ORDER BY function_name, len(parameters), function_oid
        """,
        [list(DUCKDB_KINDS)],
    ).fetchall()
    groups: dict[tuple[object, ...], list[tuple[list[str], str, str]]] = {}
    for name, kind, names, types, varargs, returns, categories in rows:
        if not DUCKDB_NAME.fullmatch(name) or name.startswith(("__", "pg_")):
            continue
        types = [(t or "ANY").replace('"NULL"', "ANY") for t in (types or [None] * len(names))]
        result = "TABLE" if kind in ("table", "table_macro") else (returns or "ANY")
        if result == "TABLE":
            names = names[: duckdb_positional(con, name, types)]
            types = types[: len(names)]
        result = result.replace('"NULL"', "ANY")
        page = next((DUCKDB_PAGES[c] for c in categories if c in DUCKDB_PAGES), None)
        page = page or DUCKDB_PAGES.get(kind, "overview")
        call = f"{name}({{}}) OVER ()" if kind == "window" else f"{name}({{}})"
        key = (name, None if result == "TABLE" else call, tuple(names), varargs)
        groups.setdefault(key, []).append((types, result, page))
    arities: dict[str, set[int]] = {}
    for name, _, names, _ in groups:
        arities.setdefault(name, set()).add(len(names))
    lines: dict[str, str] = {}
    for (name, call, names, varargs), overloads in groups.items():
        required = len(names)
        if call and not varargs:
            required = duckdb_required(con, call, len(names), arities[name] - {len(names)})
        if len(overloads) > DUCKDB_OVERLOADS:
            merged = [{types[i] for types, _, _ in overloads} for i in range(len(names))]
            results = {result for _, result, _ in overloads}
            overloads = [
                (
                    [kinds.pop() if len(kinds) == 1 else "ANY" for kinds in merged],
                    results.pop() if len(results) == 1 else "ANY",
                    overloads[0][2],
                )
            ]
        for types, result, page in overloads:
            params = duckdb_optional(
                [f"{n}: {t}" for n, t in zip(names, types, strict=True)], required
            )
            if varargs:
                params += f"[{', ' if params else ''}{varargs}, ...]"
            lines.setdefault(f"{name}({params}) -> {result}", f"{page}.html")
    return [f"{line}\t{doc}" for line, doc in lines.items()]


MYSQL_VERSION = "8.4"
MYSQL_DOCS = f"https://dev.mysql.com/doc/refman/{MYSQL_VERSION}/en/"
MYSQL_MODIFIERS = {"over_clause", "null_treatment", "from_first_last"}
MYSQL_SYNTAX = {"exists"}
MYSQL_FORMS = {
    "group_concat(expr[, ...])": "aggregate-functions.html",
    "geomcollection()": "gis-mysql-specific-functions.html",
    "geometrycollection()": "gis-mysql-specific-functions.html",
    "atan2(X)": "mathematical-functions.html",
}
MYSQL_CALL = re.compile(r"\s*([A-Za-z_]\w*)(\()?")
MYSQL_MODIFIER = re.compile(r"\s*\[?(\w+)\]?")
MYSQL_NEXT = re.compile(r"\s*(?:,|$)")
MYSQL_KEYWORD_OPTION = re.compile(r"\s*\[[^\[\]]*(?:[|{]|\b[A-Z]{2,}\b)[^\[\]]*\]")


def mysql_calls(text: str) -> list[tuple[str, str]]:
    text = re.sub(r"\s+", " ", text)
    calls = []
    at = 0
    while at < len(text):
        found = MYSQL_CALL.match(text, at)
        if not found:
            break
        name, paren = found.groups()
        at = found.end()
        if paren:
            depth, start = 1, at
            while at < len(text) and depth:
                depth += {"(": 1, ")": -1}.get(text[at], 0)
                at += 1
            if depth:
                break
            calls.append((name, text[start : at - 1]))
        elif not MYSQL_NEXT.match(text, at):
            break
        while (modifier := MYSQL_MODIFIER.match(text, at)) and modifier[1] in MYSQL_MODIFIERS:
            at = modifier.end()
        at = re.compile(r"\s*,?").match(text, at).end()  # type: ignore[union-attr]
    return calls


def mysql_parameters(arguments: str) -> str | None:
    if re.match(r"\s*DISTINCT\b", arguments):
        return None
    arguments = re.sub(r"^\s*\[DISTINCT\]\s+", "", arguments)
    arguments = re.sub(r"\[\s*,\s*(\w+)\s*\|\s*\w+\s*\]", r"[,\1]", arguments)
    while (shorter := MYSQL_KEYWORD_OPTION.sub("", arguments)) != arguments:
        arguments = shorter
    if re.search(r"[{|(]|\b[A-Z]{2,}\b", arguments):
        return None
    for pattern, replacement in (
        (r"\]\s*\.\.\.", ", ...]"),
        (r"\s*,\s*", ", "),
        (r"\s*\[\s*,\s*", "[, "),
        (r"\s*\[\s*", "["),
        (r"\s*\]", "]"),
        (r"(\w)\s*\.\.\.", r"\1, ..."),
        (r",\s*\[(?!,)", "[, "),
        (r"(\w)\[(?!,)[^\[\]]*\]", r"\1"),
        (r"(\w+1)(?:, \w+\d)+, \.\.\.", r"\1[, ...]"),
    ):
        arguments = re.sub(pattern, replacement, arguments)
    return arguments.strip()


def mysql_catalog(dsn: str) -> tuple[str, list[str]]:
    import pymysql  # noqa: PLC0415  # only this dialect needs it

    url = urllib.parse.urlparse(dsn)
    conn = pymysql.connect(
        host=url.hostname or "localhost",
        port=url.port or 3306,
        user=url.username or "root",
        password=url.password or "",
    )
    with conn.cursor() as cursor:
        cursor.execute("SELECT version()")
        (version,) = cursor.fetchone()
        if not version.startswith(f"{MYSQL_VERSION}."):
            raise SystemExit(f"MySQL {MYSQL_VERSION} expected, found {version}")
        cursor.execute(
            """
            SELECT t.url, t.description FROM mysql.help_topic t JOIN mysql.help_category c
            USING (help_category_id)
            WHERE c.name LIKE '%Function%' OR c.name LIKE '%Operators%'
                OR c.name IN ('Geometry Constructors', 'XML', 'GTID')
            ORDER BY t.help_topic_id
            """
        )
        topics = cursor.fetchall()
    conn.close()
    lines: dict[str, str] = {}
    for url, description in topics:
        syntax = description.removeprefix("Syntax:\n").split("\n\n", 1)[0]
        for name, arguments in mysql_calls(syntax):
            parameters = mysql_parameters(arguments)
            if parameters is not None and name.lower() not in MYSQL_SYNTAX:
                lines.setdefault(f"{name.lower()}({parameters})", url.removeprefix(MYSQL_DOCS))
    lines.update(MYSQL_FORMS)
    return f"mysql.help_topic of MySQL {version}", [f"{line}\t{doc}" for line, doc in lines.items()]


SQLITE_DOCS = "https://www.sqlite.org/"
SQLITE_MATH = (
    "acos acosh asin asinh atan atan2 atanh ceil ceiling cos cosh degrees exp floor ln log log10"
    " log2 mod pi pow power radians sign sin sinh sqrt tan tanh trunc"
)
SQLITE_JSONB = (
    "jsonb jsonb_array jsonb_extract jsonb_group_array jsonb_group_object jsonb_insert"
    " jsonb_object jsonb_patch jsonb_remove jsonb_replace jsonb_set"
)
SQLITE_SINCE = {
    "iif": "3.32",
    "substring": "3.34",
    **dict.fromkeys(SQLITE_MATH.split(), "3.35"),
    **dict.fromkeys(["format", "unixepoch"], "3.38"),
    "unhex": "3.41",
    "json_error_position": "3.42",
    **dict.fromkeys(["octet_length", "timediff"], "3.43"),
    **dict.fromkeys(["concat", "concat_ws", "string_agg"], "3.44"),
    **dict.fromkeys(SQLITE_JSONB.split(), "3.45"),
    "json_pretty": "3.46",
    "if": "3.48",
    **dict.fromkeys(["unistr", "unistr_quote"], "3.50"),
    **dict.fromkeys(["jsonb_each", "jsonb_tree"], "3.51"),
    **dict.fromkeys(["median", "percentile", "percentile_cont", "percentile_disc"], "3.51"),
    **dict.fromkeys(["json_array_insert", "jsonb_array_insert"], "3.53"),
}
SQLITE_PAGES = (
    "lang_corefunc.html",
    "lang_aggfunc.html",
    "lang_datefunc.html",
    "lang_mathfunc.html",
    "windowfunctions.html",
    "json1.html",
)
SQLITE_TABLES = {"json_each", "json_tree", "jsonb_each", "jsonb_tree"}
SQLITE_FORMS = re.compile(
    r'<a name="(\w+)"></a>\s*<dt><p><b>(.*?)</b></dt>'
    r"|<li value='\d+'>\s*<a href='#(\w+)'>(.*?)</li>"
    r"|<li> (<b>\w+\(</b>.*?)</li>"
    r"|<dt><p><b>(\w+\([^<]*\).*?)</b>\s*</p></dt>",
    re.S,
)
SQLITE_PROSE = {
    "json_pretty(json[, indent])": "json1.html#jpretty",
    "generate_series(start[, stop[, step]]) -> TABLE": "series.html",
}
SQLITE_PRAGMA_ARGUMENTS = ("", "[argument]", "[argument[, schema]]")


def sqlite_least(con: sqlite3.Connection) -> dict[str, int]:
    least: dict[str, int] = {}
    for name, narg in con.execute("SELECT name, narg FROM pragma_function_list"):
        count = narg if narg >= 0 else max(-narg - 2, 0)
        least[name] = min(least.get(name, count), count)
    return least


def sqlite_form(arguments: str) -> tuple[list[str], bool]:
    params = [p.strip().replace("-", "_") for p in arguments.split(",") if p.strip()]
    if "..." not in params:
        return params, False
    params = [p.rstrip("0123456789") for p in params[: params.index("...")]]
    return [p for i, p in enumerate(params) if not i or p != params[i - 1]], True


def sqlite_signature(name: str, params: list[str], variadic: bool, required: int) -> str:
    head, rest = params[:required], params[required:] + ["..."] * variadic
    optional = f"[{', ' if head else ''}{', '.join(rest)}]" if required < len(params) else ""
    if not optional and variadic:
        head.append("...")
    result = " -> TABLE" if name in SQLITE_TABLES else ""
    return f"{name}({', '.join(head)}{optional}){result}"


def sqlite_pragmas(con: sqlite3.Connection) -> dict[str, str]:
    lines = {}
    for (pragma,) in con.execute("PRAGMA pragma_list").fetchall():
        try:
            con.execute(f"SELECT * FROM pragma_{pragma} LIMIT 0")
        except sqlite3.OperationalError:
            continue
        try:
            con.execute(f"SELECT * FROM pragma_{pragma}(NULL, NULL, NULL) LIMIT 0")
            most = 2
        except sqlite3.OperationalError as error:
            found = re.search(r"max (\d)", str(error))
            most = int(found[1]) if found else 2
        line = f"pragma_{pragma}({SQLITE_PRAGMA_ARGUMENTS[most]}) -> TABLE"
        lines[line] = f"pragma.html#pragma_{pragma}"
    return lines


def sqlite_catalog() -> list[str]:
    con = sqlite3.connect(":memory:")
    least = sqlite_least(con)
    forms: list[tuple[str, list[str], bool, str]] = []
    for page in SQLITE_PAGES:
        with urllib.request.urlopen(SQLITE_DOCS + page) as response:
            source = response.read().decode()
        for found in SQLITE_FORMS.finditer(source):
            anchor = found[1] or found[3]
            doc = f"{page}#{anchor}" if anchor else page
            for name, arguments in re.findall(
                r"(\w+)\(([^()]*)\)", text(found[2] or found[4] or found[5] or found[6])
            ):
                forms.append((name, *sqlite_form(arguments), doc))
    fewest: dict[str, int] = {}
    for name, params, _, _ in forms:
        fewest[name] = min(fewest.get(name, len(params)), len(params))
    lines: dict[str, str] = {}
    for name, params, variadic, doc in forms:
        required = len(params)
        if required == fewest[name] and least.get(name, required) < required:
            required = fewest[name] = least[name]
        lines.setdefault(sqlite_signature(name, params, variadic, required), doc)
    lines = {line: doc for line, doc in lines.items() if not line.startswith("json_pretty(")}
    lines.update(SQLITE_PROSE)
    lines.update(sqlite_pragmas(con))
    return [
        f"{line}\t{doc}"
        + (f"\t{SQLITE_SINCE[name]}" if (name := line.split("(", 1)[0]) in SQLITE_SINCE else "")
        for line, doc in lines.items()
    ]


MARIADB_VERSION = "12.3"
MARIADB_NO_FUNCTION = 1305
MARIADB_KEYWORDS = {"against", "convert", "match", "options", "vector"}
MARIADB_FORMS = {
    "date_add(date, interval)": "sql-functions/date-time-functions/date_add",
    "date_sub(date, interval)": "sql-functions/date-time-functions/date_sub",
    "get_format(type, format)": "sql-functions/date-time-functions/get_format",
    "kdf(key_str, salt[, info[, kdf_name[, width]]])": "sql-functions/secondary-functions/encryption-hashing-and-compression-functions/kdf",
    "nextval(sequence_name)": "sql-structure/sequences/sequence-functions/nextval",
    "lastval(sequence_name)": "sql-structure/sequences/sequence-functions/lastval",
    "master_gtid_wait(gtid_list[, timeout])": "sql-functions/secondary-functions/miscellaneous-functions/master_gtid_wait",
    "json_schema_valid(schema, json)": "sql-functions/special-functions/json-functions/json_schema_valid",
    "st_mlinefromwkb(wkb[, srid])": "sql-statements/geometry-constructors/wkb/st_geomfromwkb",
    "st_mpointfromwkb(wkb[, srid])": "sql-statements/geometry-constructors/wkb/st_geomfromwkb",
    "st_mpolyfromwkb(wkb[, srid])": "sql-statements/geometry-constructors/wkb/st_geomfromwkb",
    "st_multilinestringfromwkb(wkb[, srid])": "sql-statements/geometry-constructors/wkb/st_geomfromwkb",
    "st_multipointfromwkb(wkb[, srid])": "sql-statements/geometry-constructors/wkb/st_geomfromwkb",
    "st_multipolygonfromwkb(wkb[, srid])": "sql-statements/geometry-constructors/wkb/st_geomfromwkb",
    "st_mpolyfromtext(wkt[, srid])": "sql-statements/geometry-constructors/wkt/st_geomfromtext",
    "st_multipolygonfromtext(wkt[, srid])": "sql-statements/geometry-constructors/wkt/st_geomfromtext",
}
MARIADB_DOCS = "https://mariadb.com/docs/server/reference/"
MARIADB_SOURCE = "https://raw.githubusercontent.com/mariadb-corporation/mariadb-docs/a3fd5a98c013aaa4f1f3a6757520d01b3aef53dd/server/reference/"
MARIADB_SYNTAX_BLOCK = re.compile(r"^## Syntax\s*\n(?:(?!^## ).)*?```[^\n]*\n(.*?)```", re.S | re.M)
MARIADB_SPACED_CALL = re.compile(r"\b([A-Z_][A-Z0-9_]*) +\(")
MARIADB_PAGES = re.compile(r"/reference/(?!data-types/|plugins/)")
MARIADB_REPEATED = re.compile(r"(\w+), \1, \.\.\.$")


def mariadb_page(path: str) -> str:
    for candidate in (f"{path}.md", f"{path}/README.md"):
        try:
            with urllib.request.urlopen(MARIADB_SOURCE + candidate) as response:
                return response.read().decode()
        except urllib.error.HTTPError:
            continue
    return ""


def mariadb_accepts(cursor: Any, call: str) -> bool:
    try:
        cursor.execute(f"SELECT {call}")
    except Exception as error:  # noqa: BLE001  # the server's error code tells
        return error.args[0] != MARIADB_NO_FUNCTION
    return True


def mariadb_runs(cursor: Any, line: str) -> bool:
    name, parameters = line.rstrip(")").split("(", 1)
    required = parameters.split("[", 1)[0]
    nulls = ", ".join("NULL" for _ in required.split(","))
    return mariadb_accepts(cursor, f"{name}()") or mariadb_accepts(cursor, f"{name}({nulls})")


def mariadb_catalog(dsn: str) -> tuple[str, list[str]]:
    import pymysql  # noqa: PLC0415  # only this dialect needs it

    url = urllib.parse.urlparse(dsn)
    conn = pymysql.connect(
        host=url.hostname or "localhost",
        port=url.port or 3306,
        user=url.username or "root",
        password=url.password or "",
    )
    with conn.cursor() as cursor:
        cursor.execute("SELECT version()")
        (version,) = cursor.fetchone()
        if not version.startswith(f"{MARIADB_VERSION}."):
            raise SystemExit(f"MariaDB {MARIADB_VERSION} expected, found {version}")
        cursor.execute("SELECT url FROM mysql.help_topic ORDER BY help_topic_id")
        urls = [url for (url,) in cursor.fetchall() if MARIADB_PAGES.search(url)]
        lines: dict[str, str] = {}
        for page in urls:
            path = page.split("/reference/", 1)[1]
            found = MARIADB_SYNTAX_BLOCK.search(mariadb_page(path))
            if not found:
                continue
            for syntax in found[1].splitlines():
                for name, arguments in mysql_calls(MARIADB_SPACED_CALL.sub(r"\1(", syntax)):
                    parameters = mysql_parameters(arguments)
                    if parameters is not None:
                        parameters = MARIADB_REPEATED.sub(r"\1, ...", parameters)
                    if (
                        parameters is not None
                        and parameters.count("[") == parameters.count("]")
                        and name.lower() not in MARIADB_KEYWORDS
                    ):
                        lines.setdefault(f"{name.lower()}({parameters})", path)
        lines.update(MARIADB_FORMS)
        lines = {line: doc for line, doc in lines.items() if mariadb_runs(cursor, line)}
    conn.close()
    return (
        f"mysql.help_topic of MariaDB {version} and the Syntax of each topic's page",
        [f"{line}\t{doc}" for line, doc in lines.items()],
    )


COCKROACHDB_VERSION = "26.4"
COCKROACHDB_DOCS = f"https://docs.cockroachlabs.com/docs/v{COCKROACHDB_VERSION}/"
COCKROACHDB_KINDS = {"a": "Aggregate", "w": "Window"}
COCKROACHDB_FORMS = {
    "coalesce(value: anyelement, ...) -> anyelement": "scalar-expressions#coalesce-and-ifnull-expressions",
    "nullif(value1: anyelement, value2: anyelement) -> anyelement": "scalar-expressions#nullif-expressions",
    "if(condition: bool, then: anyelement, else: anyelement) -> anyelement": "scalar-expressions#if-expressions",
    "ifnull(value1: anyelement, value2: anyelement) -> anyelement": "scalar-expressions#coalesce-and-ifnull-expressions",
    "iferror(value: anyelement, fallback: anyelement[, code: string]) -> anyelement": "scalar-expressions#iferror-expressions",
    "iserror(value: anyelement[, code: string]) -> bool": "scalar-expressions#iserror-expressions",
    "grouping(expression: anyelement, ...) -> int": "functions-and-operators#special-syntax-forms",
    "json_array(value: anyelement, ...) -> jsonb": "functions-and-operators#special-syntax-forms",
    "row(value: anyelement, ...) -> tuple": "scalar-expressions#tuple-constructors",
    "date(value: anyelement) -> date": "scalar-expressions#explicit-type-coercions",
    "text(value: anyelement) -> string": "scalar-expressions#explicit-type-coercions",
}


def cockroachdb_catalog(dsn: str) -> tuple[str, list[str]]:
    import psycopg  # noqa: PLC0415  # only this dialect needs it

    with psycopg.connect(dsn, autocommit=True) as con:
        con.execute("SET allow_unsafe_internals = true")
        version = con.execute("SELECT version()").fetchone()[0].split()[2]
        kinds = dict(
            con.execute(
                "SELECT proname, max(prokind) FROM pg_catalog.pg_proc WHERE prokind IN ('a', 'w') GROUP BY 1"
            ).fetchall()
        )
        rows = con.execute(
            "SELECT function, signature, category FROM crdb_internal.builtin_functions "
            "WHERE schema = 'pg_catalog' ORDER BY function"
        ).fetchall()
    lines = []
    for name, signature, category in rows:
        section = COCKROACHDB_KINDS.get(kinds.get(name, ""), category)
        anchor = re.sub(r"[^a-z0-9]+", "-", section.lower()).strip("-")
        signature = re.sub(r"(\(|, )([^,(]+)\.\.\.\)", r"[\1\2, ...])", signature).replace(
            "[(", "(["
        )
        lines.append(f"{name}{signature}\tfunctions-and-operators#{anchor}-functions")
    lines += [f"{form}\t{page}" for form, page in COCKROACHDB_FORMS.items()]
    return f"crdb_internal.builtin_functions of CockroachDB {version}", lines


def render(dialect: str, docs: str, source: str, lines: list[str]) -> str:
    header = [
        f"# Built-in functions of {dialect}, from {source}.",
        "# Generated by scripts/generate_function_catalog.py; do not edit.",
        f"# docs: {docs}",
    ]
    return "\n".join(header + sorted(lines, key=lambda line: line.split("(", 1)[0])) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument(
        "dialect", choices=["postgres", "duckdb", "mysql", "mariadb", "cockroachdb", "sqlite"]
    )
    args = parser.parse_args()
    match args.dialect:
        case "postgres":
            text = render(
                "postgres",
                POSTGRES_DOCS,
                f"{POSTGRES_SOURCE}, monitoring.sgml and pg_proc.dat",
                postgres(),
            )
            (OUTPUT / "postgres-volatility.txt").write_text(postgres_volatility())
        case "duckdb":
            text = render("duckdb", DUCKDB_DOCS, DUCKDB_SOURCE, duckdb_catalog())
        case "sqlite":
            text = render(
                "sqlite",
                SQLITE_DOCS,
                f"the SQLite 3 documentation and PRAGMA pragma_list of SQLite {sqlite3.sqlite_version}",
                sqlite_catalog(),
            )
        case "cockroachdb":
            text = render(
                "cockroachdb",
                COCKROACHDB_DOCS,
                *cockroachdb_catalog(os.environ["SQLTY_COCKROACHDB_DSN"]),
            )
        case "mariadb":
            text = render(
                "mariadb", MARIADB_DOCS, *mariadb_catalog(os.environ["SQLTY_MARIADB_DSN"])
            )
        case _:
            text = render("mysql", MYSQL_DOCS, *mysql_catalog(os.environ["SQLTY_MYSQL_DSN"]))
    (OUTPUT / f"{args.dialect}.txt").write_text(text)


if __name__ == "__main__":
    main()
