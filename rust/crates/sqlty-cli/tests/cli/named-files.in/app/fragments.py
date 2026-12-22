from typing import LiteralString

from app.db import fetch_all

COLUMNS = "id, nope"


def where(strict: bool) -> LiteralString:
    if strict:
        return "missing_col = 1"
    return "id = 1"


own = fetch_all("SELECT own_bad FROM users", dict)
