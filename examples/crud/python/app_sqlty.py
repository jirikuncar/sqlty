import datetime
from typing import TypedDict

import psycopg
from serve import DSN, serve

from sqlty import SQL
from sqlty.drivers.psycopg import execute


class User(TypedDict):
    id: int
    email: str
    name: str | None
    created_at: datetime.datetime


get_user_query = SQL[User, tuple[int]](
    "--sql\nSELECT id, email, name, created_at FROM users WHERE id = %s"
)
add_user_query = SQL[User, tuple[str, str | None]](
    "--sql\nINSERT INTO users (email, name) VALUES (%s, %s) RETURNING id, email, name, created_at"
)

conn = psycopg.connect(DSN, autocommit=True)


def get_user(user_id: int) -> User | None:
    return execute(conn, get_user_query, (user_id,)).fetchone()


def add_user(email: str, name: str | None) -> User | None:
    return execute(conn, add_user_query, (email, name)).fetchone()


serve(get_user, add_user)
