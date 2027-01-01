from __future__ import annotations

import tomllib
from typing import TYPE_CHECKING, NamedTuple

if TYPE_CHECKING:
    from collections.abc import Iterator
    from pathlib import Path


TEXTUAL = {"TEXT", "VARBINARY", "BIT", None}


class FunctionRule(NamedTuple):
    name: str
    result: str
    nullability: str


def function_rules(path: Path) -> Iterator[FunctionRule]:
    for rule in tomllib.loads(path.read_text())["rule"]:
        for signature in rule["signatures"]:
            call, result = " ".join(signature.split()).rsplit(" -> ", 1)
            names = call.split("(", 1)[0].split(" | ")
            if all(name == name.upper() for name in names):
                for name in names:
                    yield FunctionRule(name.lower(), result, rule["nullability"])


def parameters(overloads: list[tuple[str | None, ...]]) -> list[str | None]:
    given = [_parameter(at, overloads) for at in range(max(map(len, overloads), default=0))]
    while given and given[-1] is None:
        given.pop()
    return given


def _parameter(at: int, overloads: list[tuple[str | None, ...]]) -> str | None:
    reaching = [overload for overload in overloads if len(overload) > at]
    types = {overload[at] for overload in reaching}
    others = {overload[:at] + overload[at + 1 :] for overload in reaching}
    if len(types) == 1:
        return types.pop()
    textual = "TEXT" in types and types <= TEXTUAL and len(others) == 1
    return "TEXT" if textual else None


def slots(types: list[str], given: list[str | None]) -> str:
    places = [
        (types[at] if at < len(types) else "_", given[at] if at < len(given) else None)
        for at in range(max(len(types), len(given)))
    ]
    return ", ".join([*(f"{types}: {ty}" if ty else types for types, ty in places), "_..."])
