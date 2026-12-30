from __future__ import annotations

import os
import re
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import pytest

from sqlty import core
from tests._mdtest.parser import Section, parse
from tests._pg_seed import seed

DSN = os.environ.get("SQLTY_PG_DSN")
ROOT = Path(__file__).parent.parent
CORPUS = Path(__file__).parent / "mdtest" / "postgres"

needs_server = [
    pytest.mark.pg,
    pytest.mark.skipif(not DSN, reason="SQLTY_PG_DSN not set"),
]

KNOWN_DIFFERENCES: dict[str, str] = {}

SQL_TO_PG = {
    "SMALLINT": "int2",
    "INT": "int4",
    "INTEGER": "int4",
    "BIGINT": "int8",
    "DECIMAL": "numeric",
    "NUMERIC": "numeric",
    "FLOAT": "float4",
    "REAL": "float4",
    "DOUBLE": "float8",
    "TEXT": "text",
    "VARCHAR": "varchar",
    "CHAR": "bpchar",
    '"CHAR"': "char",
    "BOOLEAN": "bool",
    "DATE": "date",
    "TIME": "time",
    "TIMETZ": "timetz",
    "TIMESTAMP": "timestamp",
    "TIMESTAMPTZ": "timestamptz",
    "INTERVAL": "interval",
    "UUID": "uuid",
    "JSON": "json",
    "JSONB": "jsonb",
    "BYTEA": "bytea",
    "VARBINARY": "bytea",
    "INET": "inet",
    "CIDR": "cidr",
    "MACADDR": "macaddr",
    "MONEY": "money",
    "VOID": "void",
}

UNTYPED_STRING = {"text", "varchar", "bpchar", "unknown", "name"}
UNCHECKED = {"", "None", "typing.Any"}


@dataclass(frozen=True)
class Case:
    id: str
    schema_sql: str
    query: str


def _corpus() -> Iterator[Case]:
    for path in sorted(CORPUS.glob("*.md")):
        for section in parse(path):
            yield from _cases(path, section)


def _cases(path: Path, section: Section) -> Iterator[Case]:
    settings = section.settings
    schema_sql = section.schema_sql
    if schema_sql is None or settings.get("dialect", "postgres") != "postgres":
        return
    if section.directives.keys() & {"mdtest:skip", "skip", "xfail"}:
        return
    for unit in section.units:
        if unit.lang != "sql" or not any(a.kind == "columns" for a in unit.assertions):
            continue
        yield Case(f"{path.name}:{unit.lines[0][0]}", schema_sql, unit.code.text)


@dataclass(frozen=True)
class Queries:
    id: str
    schema_sql: str
    queries: list[tuple[int, str]]


def nullability_corpus() -> Iterator[Queries]:
    for path in [
        *sorted((ROOT / "tests" / "mdtest").rglob("*.md")),
        *sorted((ROOT / "docs").rglob("*.md")),
    ]:
        for section in parse(path):
            schema_sql = section.schema_sql
            if (
                schema_sql is None
                or section.settings.get("dialect", "postgres") != "postgres"
                or "skip" in section.directives
            ):
                continue
            queries = [
                (unit.lines[0][0], unit.code.text)
                for unit in section.units
                if unit.lang == "sql"
                and any(a.kind in {"columns", "inferred"} for a in unit.assertions)
            ]
            if queries:
                yield Queries(f"{path.relative_to(ROOT)}:{section.line}", schema_sql, queries)


def non_null(column: core.ColumnInfo) -> bool:
    if column.python_type is None:
        return False
    return not {"None", "typing.Any"} & set(column.python_type.split(" | "))


def _bounded(query: str) -> str:
    if not re.search(r"\bWITH RECURSIVE\b", query):
        return query
    return f"SELECT * FROM (\n{query}\n) q LIMIT 100"


def run(conn: Any, query: str) -> list[tuple[Any, ...]] | None:
    import psycopg

    try:
        with conn.transaction(force_rollback=True):
            cursor = conn.execute(_bounded(query))
            return cursor.fetchall() if cursor.description else []
    except psycopg.Error:
        return None


def _normalise(sql_type: str) -> str:
    sql_type = sql_type.strip().upper()
    if sql_type.startswith("ARRAY<") and sql_type.endswith(">"):
        return _normalise(sql_type[len("ARRAY<") : -1]).removesuffix("[]") + "[]"
    base = re.split(r"[(<\[]", sql_type, maxsplit=1)[0].strip()
    return SQL_TO_PG.get(base, base.lower())


def compare(
    ours: core.ColumnInfo,
    name: str,
    server_type: str,
    server_kind: str,
    domains: dict[str, str] | None = None,
) -> str | None:
    if ours.name != name:
        return f"name {ours.name!r}, server says {name!r}"
    if server_kind in {"d", "e", "c"}:
        return None
    if ours.sql_type is not None:
        expected = _normalise(ours.sql_type)
        expected = (domains or {}).get(expected, expected)
        if expected != server_type:
            return f"column {name!r}: type {ours.sql_type} ({expected}), server says {server_type}"
        return None
    python_type = (ours.python_type or "").removesuffix(" | None")
    string = python_type == "str" or python_type.startswith("typing.Literal['")
    if python_type in UNCHECKED or (string and server_type in UNTYPED_STRING):
        return None
    return f"column {name!r}: {python_type} has no SQL type, server says {server_type}"


def _known_difference(case_id: str) -> str | None:
    return next((why for key, why in KNOWN_DIFFERENCES.items() if case_id.startswith(key)), None)


@pytest.fixture(scope="module")
def conn() -> Iterator[Any]:
    psycopg = pytest.importorskip("psycopg")
    with psycopg.connect(DSN, autocommit=True) as conn:
        conn.execute("SET statement_timeout = '5s'")
        yield conn


def load_pg_types(conn: Any) -> dict[int, tuple[str, str]]:
    rows = conn.execute("SELECT oid, typname, typtype, typelem, typarray FROM pg_type").fetchall()
    by_oid = {oid: (name, kind, elem, array) for oid, name, kind, elem, array in rows}
    types: dict[int, tuple[str, str]] = {}
    for oid, (name, kind, elem, _) in by_oid.items():
        if elem in by_oid and by_oid[elem][3] == oid:
            element_name, element_kind, _, _ = by_oid[elem]
            types[oid] = (element_name + "[]", element_kind)
        else:
            types[oid] = (name, kind)
    return types


@pytest.fixture(scope="module")
def pg_types(conn: Any) -> dict[int, tuple[str, str]]:
    return load_pg_types(conn)


class Schemas:
    def __init__(self, conn: Any) -> None:
        self.conn = conn
        self.loaded: str | None = None
        self.seeded = False
        self.errors: list[str] = []

    def load(self, schema_sql: str, *, seeded: bool = False) -> None:
        import psycopg

        if schema_sql != self.loaded:
            self.loaded = schema_sql
            self.seeded = False
            self.errors = []
            self._reset()
            try:
                self.conn.execute(schema_sql)
            except psycopg.Error:
                for statement in re.split(r";[ \t]*\n", schema_sql):
                    if statement.strip():
                        try:
                            self.conn.execute(statement)
                        except psycopg.Error as error:
                            first = str(error).splitlines()[0]
                            self.errors.append(f"{statement.strip().splitlines()[0]}: {first}")
        if seeded and not self.seeded:
            self.seeded = True
            seed(self.conn)

    def _reset(self) -> None:
        schemas = self.conn.execute(
            "SELECT nspname FROM pg_namespace "
            "WHERE nspname NOT LIKE 'pg\\_%' AND nspname <> 'information_schema'"
        ).fetchall()
        for (name,) in schemas:
            self.conn.execute(f'DROP SCHEMA IF EXISTS "{name}" CASCADE')
        self.conn.execute("CREATE SCHEMA public")
        self.conn.execute("RESET search_path")


@pytest.fixture(scope="module")
def schemas(conn: Any) -> Schemas:
    return Schemas(conn)


def load_domains(conn: Any) -> dict[str, str]:
    rows = conn.execute(
        "SELECT d.typname, b.typname FROM pg_type d JOIN pg_type b ON b.oid = d.typbasetype "
        "WHERE d.typtype = 'd'"
    ).fetchall()
    return dict(rows)


def describe(conn: Any, query: str, schema_errors: list[str]) -> list[tuple[str, int]]:
    from psycopg import pq

    pgconn = conn.pgconn
    result = pgconn.prepare(b"sqlty_describe", query.encode())
    if result.status != pq.ExecStatus.COMMAND_OK:
        message = result.error_message.decode(errors="replace").strip().splitlines()[0]
        rejected = "; ".join(schema_errors)
        because = f" (the schema statements it rejects: {rejected})" if rejected else ""
        pytest.skip(f"the server rejects the query: {message}{because}")
    try:
        description = pgconn.describe_prepared(b"sqlty_describe")
        return [
            (description.fname(i).decode(), description.ftype(i))
            for i in range(description.nfields)
        ]
    finally:
        pgconn.exec_(b"DEALLOCATE sqlty_describe")


@pytest.mark.parametrize("case", list(_corpus()), ids=lambda case: case.id)
@needs_server[0]
@needs_server[1]
def test_matches_server(
    case: Case, conn: Any, pg_types: dict[int, tuple[str, str]], schemas: Schemas
) -> None:
    schemas.load(case.schema_sql)
    server = describe(conn, case.query, schemas.errors)
    ours = core.analyze_select(case.query, dialect="postgres", schema_sql=case.schema_sql)
    if ours is None:
        pytest.skip("sqlty does not type the query")
    if any(oid not in pg_types for _, oid in server):
        pg_types.update(load_pg_types(conn))
    domains = load_domains(conn)
    problems: list[str] = []
    if len(ours) != len(server):
        problems.append(f"{len(ours)} columns, server says {len(server)}")
    else:
        for column, (name, oid) in zip(ours, server, strict=True):
            server_type, kind = pg_types.get(oid, (f"oid {oid}", "b"))
            if problem := compare(column, name, server_type, kind, domains):
                problems.append(problem)
    if problems:
        if (why := _known_difference(case.id)) is not None:
            pytest.skip(f"known difference: {why}")
        pytest.fail(f"{case.query}\n  " + "\n  ".join(problems))


@pytest.mark.parametrize("section", list(nullability_corpus()), ids=lambda section: section.id)
@needs_server[0]
@needs_server[1]
def test_no_null_in_a_non_null_column(section: Queries, conn: Any, schemas: Schemas) -> None:
    schemas.load(section.schema_sql, seeded=True)
    problems: list[str] = []
    for line, query in section.queries:
        ours = core.analyze_select(query, dialect="postgres", schema_sql=section.schema_sql)
        rows = run(conn, query)
        if not ours or not rows or len(rows[0]) != len(ours):
            continue
        for i, column in enumerate(ours):
            if non_null(column) and any(row[i] is None for row in rows):
                problems.append(
                    f"line {line}: {column.name!r} is {column.python_type}, a row has NULL"
                )
    assert problems == []


ENDLESS = "WITH RECURSIVE r(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM r) SELECT 1"


@needs_server[0]
@needs_server[1]
def test_a_recursive_cte_reading_only_itself_never_runs(conn: Any) -> None:
    diagnostics = core.check_source(
        f'from sqlty import SQL\n\nq = SQL[tuple[int]]("--sql\\n{ENDLESS}")\n'
    )
    assert [d["rule"] for d in diagnostics] == ["unused-cte"]
    assert conn.execute(ENDLESS).fetchall() == [(1,)]
    plan = "\n".join(row[0] for row in conn.execute(f"EXPLAIN {ENDLESS}"))
    assert "Recursive Union" not in plan
    with pytest.raises(Exception, match="statement timeout"), conn.transaction():
        conn.execute("SET LOCAL statement_timeout = '100ms'")
        conn.execute(ENDLESS.removesuffix("SELECT 1") + "SELECT count(*) FROM r")


def test_corpus_is_not_empty() -> None:
    assert len(list(_corpus())) > 20
    assert len(list(nullability_corpus())) > 100
