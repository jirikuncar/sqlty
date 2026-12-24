from .ids import UserId


def fetch(user_id: UserId, maybe: UserId | None) -> None:
    t"""--sql
    SELECT {user_id}::int AS id, {maybe}::int AS maybe"""
