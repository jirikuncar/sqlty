from __future__ import annotations

import asyncio
import os
import sqlite3
import tomllib
from collections.abc import Callable, Iterator
from contextlib import closing
from pathlib import Path
from typing import Any, NamedTuple

import asyncpg
import pytest
import rustmy
from inline_snapshot import snapshot

from sqlty import SQL, _core, core
from tests._value_types import matches

CASES: dict[str, dict[str, str]] = tomllib.loads(
    (Path(__file__).parent / "fixtures" / "driver_values.toml").read_text()
)

KNOWN_GAPS: dict[str, str] = {
    "sqlite: FLOATING POINT": "SQLite gives it INTEGER affinity, which keeps a non-integral value REAL",
}

Fetch = Callable[[str, str], list[Any]]


def _check(
    dialect: str, sql_type: str, value_sql: str, fetch: Fetch, driver: str | None = None
) -> None:
    schema = f"CREATE TABLE t (c {sql_type});"
    types = dict(_core.driver_types(driver, dialect)) if driver else None
    loaded = core.load_schema(schema, dialect=dialect, types=types)
    [column] = core.analyze_select("SELECT c FROM t", dialect=dialect, schema_sql=loaded) or [None]
    assert column is not None
    values = fetch(schema, value_sql)
    python_type = column.python_type
    problems = (
        []
        if python_type is None
        else [
            f"{value!r} ({type(value).__name__}) is not {python_type}"
            for value in values
            if not matches(value, python_type)
        ]
    )
    gap = f"{driver or dialect}: {sql_type}"
    if gap in KNOWN_GAPS:
        assert problems, f"{gap} matches now: remove it from KNOWN_GAPS"
        pytest.xfail(KNOWN_GAPS[gap])
    assert not problems, f"{dialect} {sql_type}: " + "; ".join(problems)
    assert python_type is None or python_type.endswith("| None") or python_type == "typing.Any"


@pytest.mark.parametrize(("sql_type", "value_sql"), CASES["sqlite"].items())
def test_sqlite3(sql_type: str, value_sql: str) -> None:
    def fetch(schema: str, value: str) -> list[Any]:
        with closing(sqlite3.connect(":memory:")) as conn:
            conn.execute(schema)
            conn.execute(f"INSERT INTO t VALUES ({value}), (NULL)")
            return [row[0] for row in conn.execute("SELECT c FROM t")]

    _check("sqlite", sql_type, value_sql, fetch)


@pytest.fixture(scope="module")
def pg() -> Iterator[Any]:
    dsn = os.environ.get("SQLTY_PG_DSN")
    if not dsn:
        pytest.skip("SQLTY_PG_DSN not set")
    psycopg = pytest.importorskip("psycopg")
    with psycopg.connect(dsn, autocommit=True) as conn:
        yield conn


@pytest.mark.pg
@pytest.mark.parametrize(("sql_type", "value_sql"), CASES["postgres"].items())
def test_psycopg(pg: Any, sql_type: str, value_sql: str) -> None:
    def fetch(schema: str, value: str) -> list[Any]:
        pg.execute("DROP TABLE IF EXISTS pg_temp.t")
        pg.execute(schema.replace("CREATE TABLE", "CREATE TEMP TABLE"))
        pg.execute(f"INSERT INTO t VALUES ({value}), (NULL)")
        return [row[0] for row in pg.execute("SELECT c FROM t", prepare=False).fetchall()]

    _check("postgres", sql_type, value_sql, fetch)


@pytest.mark.pg
@pytest.mark.parametrize(("sql_type", "value_sql"), CASES["postgres"].items())
def test_asyncpg(pg: Any, sql_type: str, value_sql: str) -> None:
    info = pg.info
    server = {"host": info.host, "port": info.port, "user": info.user, "database": info.dbname}

    async def read(schema: str, value: str) -> list[Any]:
        conn = await asyncpg.connect(**server, password=info.password)
        try:
            await conn.execute(schema.replace("CREATE TABLE", "CREATE TEMP TABLE"))
            await conn.execute(f"INSERT INTO t VALUES ({value}), (NULL)")
            return [row[0] for row in await conn.fetch("SELECT c FROM t")]
        finally:
            await conn.close()

    _check(
        "postgres",
        sql_type,
        value_sql,
        lambda schema, value: asyncio.run(read(schema, value)),
        "asyncpg",
    )


@pytest.mark.pg
def test_asyncpg_helpers_build_records(pg: Any) -> None:
    from sqlty.drivers import asyncpg as helpers

    class Row(NamedTuple):
        id: int
        name: str

    info = pg.info
    query = SQL[Row](
        "--sql\nSELECT n::INTEGER AS id, 'u' || n AS name FROM generate_series(1, $1::INTEGER) n"
    )

    async def run() -> tuple[Any, ...]:
        conn = await asyncpg.connect(
            host=info.host,
            port=info.port,
            user=info.user,
            database=info.dbname,
            password=info.password,
        )
        try:
            return (
                await helpers.fetch(conn, query, 2),
                await helpers.fetchrow(conn, query.bind((1,))),
                await helpers.fetchval(conn, SQL[tuple[int]]("--sql\nSELECT $1::INTEGER + 1"), 1),
                await helpers.execute(conn, SQL("--sql\nSELECT 1")),
            )
        finally:
            await conn.close()

    assert asyncio.run(run()) == ([Row(1, "u1"), Row(2, "u2")], Row(1, "u1"), 2, "SELECT 1")


@pytest.fixture(scope="module")
def mysql(mysql_connect_args: dict[str, Any]) -> Iterator[Any]:
    pymysql = pytest.importorskip("pymysql")
    with closing(pymysql.connect(**mysql_connect_args)) as conn:
        yield conn


@pytest.fixture(scope="module")
def mysql_rustmy(mysql_connect_args: dict[str, Any]) -> Iterator[rustmy.Connection]:
    with closing(rustmy.connect(**mysql_connect_args)) as conn:
        yield conn


@pytest.mark.parametrize(("sql_type", "value_sql"), CASES["mysql"].items())
def test_pymysql(mysql: Any, sql_type: str, value_sql: str) -> None:
    def fetch(schema: str, value: str) -> list[Any]:
        with mysql.cursor() as cursor:
            cursor.execute("DROP TEMPORARY TABLE IF EXISTS t")
            cursor.execute(schema.replace("CREATE TABLE", "CREATE TEMPORARY TABLE"))
            cursor.execute(f"INSERT INTO t VALUES ({value}), (NULL)")
            cursor.execute("SELECT c FROM t")
            return [row[0] for row in cursor.fetchall()]

    _check("mysql", sql_type, value_sql, fetch)


@pytest.mark.parametrize(("sql_type", "value_sql"), CASES["mysql"].items())
def test_rustmy(mysql_rustmy: rustmy.Connection, sql_type: str, value_sql: str) -> None:
    def fetch(schema: str, value: str) -> list[Any]:
        with mysql_rustmy.cursor() as cursor:
            cursor.execute("DROP TEMPORARY TABLE IF EXISTS t")
            cursor.execute(schema.replace("CREATE TABLE", "CREATE TEMPORARY TABLE"))
            cursor.execute(f"INSERT INTO t VALUES ({value}), (NULL)")
            cursor.execute("SELECT c FROM t")
            return [row[0] for row in cursor.fetchall()]

    _check("mysql", sql_type, value_sql, fetch)


PARAM_TYPES = {
    "smallint": "SMALLINT",
    "integer": "INTEGER",
    "bigint": "BIGINT",
    "numeric": "NUMERIC(10, 2)",
    "real": "REAL",
    "double precision": "DOUBLE PRECISION",
    "boolean": "BOOLEAN",
    "uuid": "UUID",
    "date": "DATE",
    "time": "TIME",
    "timetz": "TIMETZ",
    "timestamp": "TIMESTAMP",
    "timestamptz": "TIMESTAMPTZ",
    "interval": "INTERVAL",
    "json": "JSON",
    "jsonb": "JSONB",
    "integer[]": "INTEGER[]",
    "bytea": "BYTEA",
    "varbit": "VARBIT",
}

# fmt: off
PARAM_TEXTS = [
    "", " ", "abc", "1", " 42 ", "-7", "0x1F", "0o17", "0b101", "1_000", "_1", "1__0", "70000",
    "2147483648", "9223372036854775808", "1.5", ".5", "5.", "1e3", "1_0.5", "1,50", "NaN",
    "-Infinity", "inf", "0x1p3", "t", "yes", "o", "of", "off", "on", "nope",
    "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11", "{A0EEBC99-9C0B4EF8-BB6D6BB9-BD380A11}",
    "a0eebc99", "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11-", "2026-11-26", "2024-02-29",
    "2026-02-29", "2026-13-01", "2026-11-26 07:00", "2026-11-26T07:00:00.5",
    "2026-11-26 24:00:00", "2026-11-26 25:00", "23:59:60", "24:00", "12:60", "25:00",
    "allballs", "now", "today", "yesterday", "epoch", "infinity", "January 8, 99 BC",
    "not a date", "Japan", "1 day 2 hours ago", "@ 1 minute", "P1Y2M", "PT", ".", "forever",
    "30:00.5", "yesterday-ish", "today-utc", "today utc", "today America/Port-au-Prince",
    "today.", "infinity/", "2025-02-29 BC", "12:30", "12", "2026", "20261204", "J2451187",
    "1999.008", "2026-12-04 10:00",
    "abcé",
    "{}", " {1,2} ", "{1,2", "[1]", "[0:1]={1,2}", "[0:1] = {1,2}", '{"a": 1}', '{"a": 1,}',
    '{"a": NaN}', "{'a': 1}", '"\\u00e9"', '"\\x"', "null",
]
# fmt: on


def reported_texts(sql_type: str) -> set[str]:
    calls = "\n".join(
        f"conn.execute('SELECT 1 FROM t WHERE c = %s', ({text!r},))" for text in PARAM_TEXTS
    )
    source = f"import psycopg\n\nconn = psycopg.connect('')\n{calls}\n"
    settings = core.Settings(schema_sql=f"CREATE TABLE t (c {sql_type});")
    lines = {
        d["line"] for d in core.check_source(source, settings) if d["rule"] == "param-type-mismatch"
    }
    return {text for line, text in enumerate(PARAM_TEXTS, start=4) if line in lines}


@pytest.mark.pg
@pytest.mark.parametrize("name", PARAM_TYPES)
def test_reported_text_is_rejected_by_postgres(pg: Any, name: str) -> None:
    found = reported_texts(PARAM_TYPES[name])
    accepted = {
        text
        for text in found
        if pg.execute("SELECT pg_input_is_valid(%s, %s)", (text, name)).fetchone()[0]
    }
    assert not accepted


def test_reported_text_counts() -> None:
    assert {
        name: len(reported_texts(sql_type)) for name, sql_type in PARAM_TYPES.items()
    } == snapshot(
        {
            "smallint": 83,
            "integer": 81,
            "bigint": 80,
            "numeric": 69,
            "real": 72,
            "double precision": 72,
            "boolean": 86,
            "uuid": 90,
            "date": 40,
            "time": 28,
            "timetz": 26,
            "timestamp": 29,
            "timestamptz": 29,
            "interval": 29,
            "json": 75,
            "jsonb": 75,
            "integer[]": 82,
            "bytea": 2,
            "varbit": 90,
        }
    )


FIRST_ROW_SCHEMA = """
CREATE TABLE teams (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, team_id INTEGER REFERENCES teams, name TEXT NOT NULL);
CREATE TABLE memberships (user_id INTEGER NOT NULL, team_id INTEGER NOT NULL, PRIMARY KEY (user_id, team_id));
"""
FIRST_ROW_DATA = """
INSERT INTO teams VALUES (1, 'a'), (2, 'a');
INSERT INTO users VALUES (1, 'x@a', 1, 'n'), (2, 'y@a', 1, 'n'), (3, 'z@a', 2, 'n');
INSERT INTO memberships VALUES (1, 1), (1, 2), (2, 1);
"""

# fmt: off
FIRST_ROW_QUERIES = [
    ("SELECT name FROM users WHERE id = ?", (1,)),
    ("SELECT name FROM users WHERE email = ?", ("x@a",)),
    ("SELECT name FROM users WHERE name = ?", ("n",)),
    ("SELECT name FROM users WHERE team_id = ?", (1,)),
    ("SELECT name FROM users WHERE id = ? OR id = ?", (1, 2)),
    ("SELECT name FROM users WHERE id IN (?, ?)", (1, 2)),
    ("SELECT name FROM users", ()),
    ("SELECT name FROM users LIMIT 1", ()),
    ("SELECT name FROM users ORDER BY id LIMIT 1 OFFSET 1", ()),
    ("SELECT count(*) FROM users", ()),
    ("SELECT team_id, count(*) FROM users GROUP BY team_id", ()),
    ("SELECT team_id, count(*) FROM users WHERE team_id = ? GROUP BY team_id", (1,)),
    ("SELECT count(*) FROM users WHERE id = ? GROUP BY team_id", (1,)),
    ("SELECT name FROM users WHERE rowid = ?", (1,)),
    ("SELECT u.name, t.name FROM users u JOIN teams t ON t.id = u.team_id WHERE u.id = ?", (1,)),
    ("SELECT u.name, t.name FROM users u LEFT JOIN teams t ON t.id = u.team_id WHERE u.id = ?", (1,)),
    ("SELECT u.name FROM users u LEFT JOIN teams t ON u.id = ? AND t.id = u.team_id", (1,)),
    ("SELECT t.name FROM teams t JOIN users u ON u.team_id = t.id WHERE t.id = ?", (1,)),
    ("SELECT 1 FROM memberships WHERE user_id = ?", (1,)),
    ("SELECT 1 FROM memberships WHERE user_id = ? AND team_id = ?", (1, 2)),
    ("SELECT 1 FROM users, teams WHERE users.id = ? AND teams.id = users.team_id", (1,)),
    ("SELECT u.name FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id = ?", (1,)),
    ("UPDATE users SET name = ? WHERE id = ? RETURNING name", ("m", 1)),
    ("UPDATE users SET name = ? WHERE team_id = ? RETURNING name", ("m", 1)),
    ("DELETE FROM memberships WHERE user_id = ? RETURNING team_id", (1,)),
    ("INSERT INTO teams (name) VALUES (?) RETURNING id", ("b",)),
    ("INSERT INTO teams (name) VALUES (?), (?) RETURNING id", ("b", "c")),
    ("INSERT OR IGNORE INTO teams (id, name) VALUES (?, ?) RETURNING id", (1, "b")),
]
# fmt: on


def _first_row_reported(sql: str) -> bool:
    source = f'import sqlite3\nconn = sqlite3.connect("")\nconn.execute({sql!r}, ()).fetchone()\n'
    diagnostics = core.check_source(
        source,
        core.Settings(
            dialect="sqlite", schema_sql=FIRST_ROW_SCHEMA, rules={"first-row-of-many": "warn"}
        ),
    )
    return any(d["rule"] == "first-row-of-many" for d in diagnostics)


@pytest.mark.parametrize(("sql", "params"), FIRST_ROW_QUERIES)
def test_queries_not_reported_return_at_most_one_row(sql: str, params: tuple[object, ...]) -> None:
    with closing(sqlite3.connect(":memory:")) as conn:
        conn.executescript(FIRST_ROW_SCHEMA + FIRST_ROW_DATA)
        returned = len(conn.execute(sql, params).fetchall())
    reported = _first_row_reported(sql)
    assert reported or returned <= 1, f"returned {returned} rows, not reported"
    assert not reported or returned > 1, f"returned {returned} rows, reported"
