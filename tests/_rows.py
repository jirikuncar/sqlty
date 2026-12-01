from __future__ import annotations

from dataclasses import dataclass
from typing import NamedTuple, Protocol, TypedDict


@dataclass
class UserDC:
    id: int
    name: str


class UserNT(NamedTuple):
    id: int
    name: str


class UserTD(TypedDict):
    id: int
    name: str


class Named(Protocol):
    id: int
    name: str
