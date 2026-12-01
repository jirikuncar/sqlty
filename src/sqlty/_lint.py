from __future__ import annotations

from typing import TypedDict


class Diagnostic(TypedDict):
    rule: str
    message: str
    severity: str
    line: int
    start: int
    end: int
    fix: list[tuple[int, int, str]]
