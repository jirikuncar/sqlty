from typing import Annotated, LiteralString

from sqlty import SQL


def fetch[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...
