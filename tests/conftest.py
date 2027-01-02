from __future__ import annotations

import os
import sys
from typing import Any
from urllib.parse import parse_qs, urlparse

import pytest

WORKER = os.environ.get("PYTEST_XDIST_WORKER")

collect_ignore = (
    [] if sys.version_info >= (3, 14) else ["test_psycopg_templates.py", "test_template_strings.py"]
)


def _worker_database(dsn: str, *, create: bool) -> str:
    import psycopg
    from psycopg import sql
    from psycopg.conninfo import conninfo_to_dict, make_conninfo

    name = f"{conninfo_to_dict(dsn).get('dbname') or 'postgres'}_{WORKER}"
    with psycopg.connect(dsn, autocommit=True) as conn:
        conn.execute(
            sql.SQL("DROP DATABASE IF EXISTS {} WITH (FORCE)").format(sql.Identifier(name))
        )
        if create:
            conn.execute(sql.SQL("CREATE DATABASE {}").format(sql.Identifier(name)))
    return make_conninfo(dsn, dbname=name)


def pytest_configure(config: pytest.Config) -> None:
    for name in ("FORCE_COLOR", "NO_COLOR"):
        os.environ.pop(name, None)
    entry = int(os.environ.get("GIT_CONFIG_COUNT", 0))
    os.environ |= {
        "GIT_CONFIG_COUNT": str(entry + 1),
        f"GIT_CONFIG_KEY_{entry}": "maintenance.auto",
        f"GIT_CONFIG_VALUE_{entry}": "false",
    }
    if WORKER and (dsn := os.environ.get("SQLTY_PG_DSN")):
        os.environ["SQLTY_PG_SERVER_DSN"] = dsn
        os.environ["SQLTY_PG_DSN"] = _worker_database(dsn, create=True)


def pytest_unconfigure(config: pytest.Config) -> None:
    if WORKER and (dsn := os.environ.get("SQLTY_PG_SERVER_DSN")):
        _worker_database(dsn, create=False)


def _server(variable: str) -> str:
    dsn = os.environ.get(variable)
    if not dsn:
        pytest.skip(f"{variable} not set")
    return dsn


@pytest.fixture(scope="session")
def postgres_dsn() -> str:
    return _server("SQLTY_PG_DSN")


@pytest.fixture(scope="session")
def cockroachdb_dsn() -> str:
    return _server("SQLTY_COCKROACHDB_DSN")


@pytest.fixture(scope="session")
def mysql_connect_args() -> dict[str, Any]:
    url = urlparse(_server("SQLTY_MYSQL_DSN"))
    return {
        "host": url.hostname or "localhost",
        "port": url.port or 3306,
        "user": url.username or "root",
        "password": url.password or "",
        "database": url.path.lstrip("/"),
        "autocommit": True,
        **{key: values[0] for key, values in parse_qs(url.query).items()},
    }
