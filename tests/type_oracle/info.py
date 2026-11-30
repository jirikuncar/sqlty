from __future__ import annotations

import ast
import datetime
import decimal
import functools
import ipaddress
import operator
import typing
import uuid

if typing.TYPE_CHECKING:
    pass


class TypeInfo:
    __slots__ = (
        "name",
        "fields",
        "kind",
        "required",
        "closed",
        "extra_items",
        "extra_items_readonly",
        "extra_items_type",
        "field_types",
        "owner",
        "lineno",
        "bases",
        "errors",
        "columns",
        "opaque",
        "allows_extra",
        "lax",
        "annotations",
        "aliases",
        "module",
        "coerced",
    )

    def __init__(
        self,
        name: str,
        fields: list[tuple[str, str]],
        kind: str,
        *,
        required: frozenset[str] | None = None,
        closed: bool = False,
        extra_items: str | None = None,
    ) -> None:
        self.name = name
        self.fields = fields
        self.kind = kind
        self.required = frozenset(n for n, _ in fields) if required is None else required
        self.closed = closed
        self.extra_items = extra_items
        self.extra_items_readonly = False
        self.extra_items_type: typing.Any = None
        self.field_types: dict[str, typing.Any] = {}
        self.owner = name
        self.lineno = 0
        self.bases: list[str] = []
        self.errors: list[str] = []
        self.columns: dict[str, str] = {}
        self.opaque: frozenset[str] = frozenset()
        self.allows_extra = False
        self.lax: frozenset[str] = frozenset()
        self.annotations: dict[str, ast.expr] = {}
        self.aliases: dict[str, str] = {}
        self.module: str | None = None
        self.coerced: typing.Callable[[], TypeInfo] | None = None

    @property
    def keyed(self) -> bool:
        return self.closed or self.extra_items is not None

    def __repr__(self) -> str:
        return f"TypeInfo({self.name!r}, fields={self.fields!r}, kind={self.kind!r})"


PYTHON_TYPE_MAP: dict[str, type] = {
    "int": int,
    "str": str,
    "float": float,
    "bool": bool,
    "bytes": bytes,
    "list": list,
    "dict": dict,
    "datetime.date": datetime.date,
    "datetime.datetime": datetime.datetime,
    "datetime.time": datetime.time,
    "datetime.timedelta": datetime.timedelta,
    "uuid.UUID": uuid.UUID,
    "decimal.Decimal": decimal.Decimal,
    "typing.Any": typing.Any,
    "None": type(None),
    "ipaddress.IPv4Address": ipaddress.IPv4Address,
    "ipaddress.IPv6Address": ipaddress.IPv6Address,
    "ipaddress.IPv4Interface": ipaddress.IPv4Interface,
    "ipaddress.IPv6Interface": ipaddress.IPv6Interface,
    "ipaddress.IPv4Network": ipaddress.IPv4Network,
    "ipaddress.IPv6Network": ipaddress.IPv6Network,
}


def _column_type(python_type: str) -> typing.Any:
    """The type object of an inferred column type; ``list[T]`` is ``list``, ``A | B`` a union, unknown is None.

    Example:
        >>> _column_type("list[decimal.Decimal]"), _column_type("int | str"), _column_type("nope")
        (<class 'list'>, int | str, None)
        >>> _column_type("None")  # a VOID result
        <class 'NoneType'>
    """
    if python_type.startswith("list["):
        return list
    members = [PYTHON_TYPE_MAP.get(name.strip()) for name in python_type.split(" | ")]
    if None in members:
        return None
    return functools.reduce(operator.or_, members)
