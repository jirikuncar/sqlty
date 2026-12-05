"""sqlty.JSON is a recursive alias that code narrows before use.

mypy: ok
pyright: ok
ty: ok
"""

import typing
from psycopg import Connection

import sqlty
from sqlty import JSON, SQL
from sqlty.drivers.psycopg import execute


class Doc(typing.TypedDict):
    id: int
    data: sqlty.JSON


EVENTS = SQL[tuple[int, sqlty.JSON]]("--sql\nSELECT id, data FROM events")
DOCS = SQL[tuple[Doc]](
    "--sql\nSELECT jsonb_build_object('id', id, 'data', data) AS doc FROM events"
)


def items(value: JSON) -> list[JSON]:
    if isinstance(value, dict):
        return list(value.values())
    match value:
        case list():
            return value
        case str() | int() | float() | bool() | None:
            return []


def count(conn: Connection[tuple[object, ...]]) -> int:
    rows = execute(conn, EVENTS).fetchall()
    docs = execute(conn, DOCS).fetchall()
    return sum(len(items(data)) for _, data in rows) + sum(
        len(items(doc["data"])) for (doc,) in docs
    )
