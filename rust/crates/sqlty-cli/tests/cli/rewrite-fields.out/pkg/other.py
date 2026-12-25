from sqlty import SQLTemplate
from .ids import UserId


def fetch(user_id: UserId, maybe: UserId | None) -> None:
    SQLTemplate[tuple[int, int | None]](t"""--sql
    SELECT {user_id}::int AS id, {maybe}::int AS maybe""")
