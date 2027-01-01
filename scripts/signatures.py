from __future__ import annotations

import tomllib
from typing import TYPE_CHECKING, NamedTuple

if TYPE_CHECKING:
    from collections.abc import Iterator
    from pathlib import Path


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
