from typing import Any, LiteralString, NewType

from psycopg import AsyncConnection

Tx = NewType('Tx', AsyncConnection[Any])

STRICT = 'count(*)'
LOOSE = 'count(nope5)'


async def fetch_value(conn: AsyncConnection[Any], query: Any, **params: Any) -> Any:
    return await (await conn.execute(query, params)).fetchone()


def count_expr(*, strict: bool) -> LiteralString:
    return STRICT if strict else LOOSE


async def same_module(conn: AsyncConnection[Any]) -> Any:
    return await fetch_value(conn, 'SELECT nope4 FROM users')
