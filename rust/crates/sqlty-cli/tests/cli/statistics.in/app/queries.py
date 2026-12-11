from typing import Any

from psycopg import AsyncConnection, sql

from app.db import Tx, count_expr, fetch_value


async def driver(conn: AsyncConnection[Any]) -> None:
    await conn.execute('DELETE FROM users WHERE nope1 = %(id)s', {'id': 1})


async def driver_newtype(tx: Tx) -> None:
    await tx.execute('DELETE FROM users WHERE id = %(id)s', {})


async def inline_conditional(conn: AsyncConnection[Any], by_name: bool) -> Any:
    return await fetch_value(
        conn, sql.SQL('SELECT {col} FROM users').format(col=sql.SQL('nope3') if by_name else sql.SQL('id'))
    )


async def fragment(conn: AsyncConnection[Any], strict: bool) -> Any:
    return await fetch_value(conn, 'SELECT ' + count_expr(strict=strict) + ' FROM users')


async def marked(conn: AsyncConnection[Any]) -> None:
    await conn.execute('--sql\nDELETE FROM users WHERE nope0 = %(id)s', {'id': 1})
