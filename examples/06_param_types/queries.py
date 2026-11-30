import datetime
import typing

from sqlty import SQL


# sqlty: generated
class ByIdParams(typing.TypedDict):
    id: int | None


by_id = SQL[tuple[str, str | None], ByIdParams](
    "--sql\nSELECT name, email FROM users WHERE id = %(id)s"
)
born_after = SQL[tuple[int, str], tuple[datetime.date | None]](
    "--sql\nSELECT id, name FROM users WHERE born > %s"
)
rename = "--sql\nUPDATE users SET name = %s WHERE id = %s"
