from collections.abc import Iterable
from types import UnionType
from typing import Union, get_args, get_origin, is_typeddict


def uniform(form: object) -> object:
    if get_origin(form) not in (Union, UnionType):
        return form
    for shape in (tuple, dict):
        if all(
            (get_origin(member) or member) is shape or (shape is dict and is_typeddict(member))
            for member in get_args(form)
        ):
            return shape
    return form


def only_value(row: Iterable[object] | None) -> object:
    if row is None:
        raise LookupError("query returned no rows")
    (value,) = row
    return value
