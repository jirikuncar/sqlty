from typing import TypedDict

from app.service import a


class User(TypedDict):
    id: str
    name: str


class Nick(TypedDict):
    nick: str | None


class Alone(TypedDict):
    name: str | None
