from __future__ import annotations

import importlib.metadata
from collections.abc import Callable
from typing import NamedTuple

from sqlty import _core


class Rule(NamedTuple):
    name: str
    default_severity: str
    fixable: bool
    description: str
    group: str


RULES: dict[str, Rule] = {name: Rule(name, *rest) for name, *rest in _core.rules()}
NAME_RULES: tuple[str, ...] = tuple(_core.name_rules())


def _console_script() -> Callable[[list[str] | None], None]:
    [script] = importlib.metadata.entry_points(group="console_scripts", name="sqlty")
    return script.load()


def main(argv: list[str]) -> None:
    _console_script()(argv)
