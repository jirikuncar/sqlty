"""Row types read in Rust (``sqlty._core.type_definitions``) across Python versions.

What ``check`` reads is frozen in ``tests/mdtest/types/``. ``modules()`` generates modules
of row types for the property tests of ``test_rust_rows`` and the like.
"""

from __future__ import annotations

import ast
import os
import sys
import warnings

from hypothesis import HealthCheck, settings
from hypothesis import strategies as st

from sqlty._core import type_definitions

EXAMPLES = int(os.environ.get("SQLTY_FUZZ_EXAMPLES", "300"))
VERSION = sys.version_info[:2]
FUZZ = settings(max_examples=EXAMPLES, deadline=None, suppress_health_check=list(HealthCheck))


def test_python_version() -> None:
    """A module is known in the Python versions that have it."""
    source = "import asynchat, annotationlib\nclass Row(TypedDict):\n    a: asynchat.async_chat\n    b: annotationlib.Format\n"
    old, new = (type_definitions(source, None, version) for version in ((3, 11), (3, 14)))
    assert old is not None and new is not None
    assert "a=<class 'asynchat.async_chat'>; b=None" in old[0]
    assert "a=None; b=<class 'annotationlib.Format'>" in new[0]


IMPORTS = [
    "import typing",
    "import typing as t",
    "import datetime",
    "import datetime as dt",
    "import decimal, uuid, ipaddress",
    "import pathlib, enum, http, collections",
    "import pydantic",
    "import pydantic.dataclasses",
    "import dataclasses",
    "from typing import Any, Optional, Union, List, Dict, Tuple, Literal, Annotated",
    "from typing import TypedDict, NamedTuple, NewType, Protocol, ClassVar, Never, TypeAlias",
    "from typing import Generic, TypeVar, NoReturn, Final",
    "from typing_extensions import ReadOnly, Required, NotRequired",
    "from typing import Optional as Opt, TypedDict as TD",
    "from decimal import Decimal",
    "from uuid import UUID",
    "from pathlib import Path",
    "from enum import Enum, StrEnum",
    "from collections import deque, OrderedDict",
    "from dataclasses import dataclass, field, KW_ONLY",
    "from pydantic import BaseModel, ConfigDict, Field, AliasChoices, Strict",
    "from pydantic import EmailStr, AnyUrl, SecretStr, ByteSize, Json, conint, StrictInt",
    "from pydantic import IPvAnyAddress, JsonValue, PositiveInt, Base64Bytes",
    "from pydantic.dataclasses import dataclass as pydantic_dataclass",
    "from other import Imported, UserId",
]
ATOMS = st.sampled_from(
    [
        "int",
        "str",
        "float",
        "bool",
        "bytes",
        "complex",
        "object",
        "None",
        "Any",
        "Never",
        "NoReturn",
        "list",
        "dict",
        "set",
        "frozenset",
        "tuple",
        "List",
        "Dict",
        "Tuple",
        "typing.Any",
        "t.List",
        "t.Any",
        "typing.int",
        "datetime.date",
        "datetime.datetime",
        "dt.date",
        "dt.time",
        "Decimal",
        "decimal.Decimal",
        "uuid.UUID",
        "UUID",
        "ipaddress.IPv4Address",
        "ipaddress.IPv6Network",
        "pathlib.Path",
        "Path",
        "enum.Enum",
        "Enum",
        "StrEnum",
        "http.HTTPStatus",
        "collections.OrderedDict",
        "deque",
        "pydantic.EmailStr",
        "EmailStr",
        "AnyUrl",
        "pydantic.AnyUrl",
        "SecretStr",
        "ByteSize",
        "pydantic.Json",
        "Json",
        "Json[int]",
        "conint(gt=1)",
        "pydantic.conint()",
        "StrictInt",
        "pydantic.StrictStr",
        "IPvAnyAddress",
        "JsonValue",
        "PositiveInt",
        "Base64Bytes",
        "UserId",
        "Tag",
        "Loop",
        "Email",
        "Color",
        "Both",
        "Sub",
        "Odd",
        "Plain",
        "A1",
        "A2",
        "A3",
        "Cyc1",
        "Cyc2",
        "Dup",
        "Imported",
        "Unknown",
        "mod.X",
        "T",
        "...",
        "1",
        "'int'",
        "'list[int]|None'",
        "'Email'",
        "Literal['a','b']",
        "Literal[1,True]",
        "Literal['a']",
        "Literal[1]",
        "tuple[()]",
        "typing.Literal[0]",
        "f(x)",
    ]
)


def _wrap(children: st.SearchStrategy[str]) -> st.SearchStrategy[str]:
    pair = st.tuples(children, children)
    return st.one_of(
        pair.map(" | ".join),
        children.map("Optional[{}]".format),
        children.map("Opt[{}]".format),
        children.map("t.Optional[{}]".format),
        pair.map(lambda p: f"Union[{p[0]}, {p[1]}]"),
        children.map("list[{}]".format),
        children.map("List[{}]".format),
        children.map("set[{}]".format),
        pair.map(lambda p: f"dict[{p[0]}, {p[1]}]"),
        pair.map(lambda p: f"tuple[{p[0]}, {p[1]}]"),
        children.map("tuple[{}, ...]".format),
        children.map("Annotated[{}, 1]".format),
        children.map("Annotated[{}, Field(default=1)]".format),
        children.map("Annotated[{}, Field(strict=True), Strict(False)]".format),
        children.map("Annotated[{}, Field(alias='al')]".format),
        children.map("ReadOnly[{}]".format),
        children.map("Required[{}]".format),
        children.map("NotRequired[{}]".format),
        children.map("ClassVar[{}]".format),
        children.map(repr),
        children.map("({})".format),
    )


ANNOTATIONS = st.recursive(ATOMS, _wrap, max_leaves=5)
DEFINITIONS = st.one_of(
    st.sampled_from(
        [
            "UserId = NewType('UserId', int)",
            "Loop = NewType('Loop', 'Loop')",
            "Cyc1 = Cyc2",
            "Cyc2 = Cyc1 | int",
            "class Email(str): ...",
            "class Color(enum.Enum): ...",
            "class Color(Enum):\n    RED = 1",
            "class Both(int, str): ...",
            "class Sub(Email, Plain): ...",
            "class Sub(Plain, Email): ...",
            "class Odd(datetime.datetime, datetime.date): ...",
            "class Odd(dt.date, Decimal): ...",
            "class Plain: ...",
            "@decorated\nclass Plain: ...",
            "class Plain(metaclass=M): ...",
            "class Plain:\n    def __get_validators__(cls): ...",
            "Dup = int",
            "Dup = str",
            "T = TypeVar('T')",
            "if flag:\n    A1 = str",
            "def UserId(): ...",
            "import Email",
        ]
    ),
    ANNOTATIONS.map("Tag = NewType('Tag', {})".format),
    ANNOTATIONS.map("A1 = {}".format),
    ANNOTATIONS.map("type A2 = {}".format),
    ANNOTATIONS.map("A3: TypeAlias = {}".format),
    ANNOTATIONS.map("A3: t.TypeAlias = {}".format),
)
VALUES = st.sampled_from(
    [
        "",
        " = 1",
        " = None",
        " = field(default=1)",
        " = field(default_factory=list)",
        " = field(init=False)",
        " = field()",
        " = Field(...)",
        " = Field(0)",
        " = Field(alias='al')",
        " = Field(validation_alias='va', alias='al')",
        " = Field(validation_alias=AliasChoices('a', 'b'))",
        " = Field(strict=True)",
        " = Field(strict=False, default=2)",
        " = pydantic.Field(alias=name)",
    ]
)
FIELD_NAMES = st.sampled_from(["a", "b", "c", "d", "_private", "_", "model_config"])
HEADERS = [
    "class {name}(TypedDict{base}):",
    "class {name}(TypedDict{base}, total=False):",
    "class {name}(TD{base}, closed=True):",
    "class {name}(TypedDict{base}, closed=False):",
    "class {name}(t.TypedDict{base}, extra_items={extra}):",
    "class {name}(TypedDict{base}, extra_items=ReadOnly[{extra}]):",
    "class {name}(TypedDict{base}, extra_items=Never):",
    "class {name}[T](TypedDict{base}):",
    "class {name}(TypedDict, Generic[T]{base}):",
    "class {name}(NamedTuple):",
    "class {name}(typing.NamedTuple):",
    "@dataclass\nclass {name}{bases}:",
    "@dataclasses.dataclass(frozen=True)\nclass {name}{bases}:",
    "@pydantic.dataclasses.dataclass\nclass {name}{bases}:",
    "@pydantic.dataclasses.dataclass(config=ConfigDict(strict=True))\nclass {name}{bases}:",
    "@pydantic_dataclass(config={{'strict': True, 'extra': 'allow'}})\nclass {name}{bases}:",
    "class {name}(BaseModel{base}):",
    "class {name}(pydantic.BaseModel{base}):",
    "class {name}(BaseModel{base}, strict=True):",
    "class {name}(BaseModel{base}, extra='forbid'):",
    "class {name}(BaseModel{base}, **options):",
    "class {name}(BaseModel, Generic[T]{base}):",
    "class {name}(Other{base}):",
    "class {name}(Protocol):",
    "class {name}(Protocol[T]):",
    "class {name}{bases}:",
]
CONFIGS = st.sampled_from(
    [
        "",
        "    model_config = ConfigDict(strict=True)\n",
        "    model_config = ConfigDict(populate_by_name=True, extra='allow')\n",
        "    model_config = {'extra': 'ignore', 'alias_generator': to_camel}\n",
        "    model_config: ConfigDict = ConfigDict(alias_generator=None, validate_by_name=True)\n",
        "    model_config = CONFIG\n",
        "    model_config = ConfigDict(**options)\n",
        "    __pydantic_config__ = ConfigDict(extra=Extra.forbid)\n",
        "    class Config:\n        strict = True\n        extra = 'allow'\n",
        "    x = y = 1\n",
        "    def method(self): ...\n",
    ]
)
CLASS_NAMES = ["Row", "Base", "Mid", "Leaf", "Other"]


@st.composite
def classes(draw: st.DrawFn) -> str:
    name = draw(st.sampled_from(CLASS_NAMES))
    parents = draw(st.lists(st.sampled_from(CLASS_NAMES), max_size=2))
    header = draw(st.sampled_from(HEADERS)).format(
        name=name,
        base="".join(f", {parent}" for parent in parents),
        bases=f"({', '.join(parents)})" if parents else "",
        extra=draw(ANNOTATIONS),
    )
    fields = draw(st.lists(st.tuples(FIELD_NAMES, ANNOTATIONS, VALUES), max_size=4))
    body = draw(CONFIGS) + "".join(f"    {n}: {a}{v}\n" for n, a, v in fields)
    text = f"{header}\n{body or '    pass\n'}"
    match draw(st.integers(0, 9)):
        case 0:
            return "def scope():\n" + "".join(f"    {line}\n" for line in text.splitlines())
        case 1:
            return "if flag:\n" + "".join(f"    {line}\n" for line in text.splitlines())
    return text


@st.composite
def functional(draw: st.DrawFn) -> str:
    name = draw(st.sampled_from(CLASS_NAMES))
    fields = draw(st.lists(st.tuples(st.sampled_from("abc"), ANNOTATIONS), max_size=3))
    match draw(st.integers(0, 3)):
        case 0:
            items = ", ".join(f"({n!r}, {a})" for n, a in fields)
            return f"{name} = NamedTuple({name!r}, [{items}])\n"
        case 1:
            items = ", ".join(f"{n!r}: {a}" for n, a in fields)
            return f"{name} = TypedDict({name!r}, {{{items}}}, total=False)\n"
        case 2:
            items = ", ".join(f"{n!r}: {a}" for n, a in fields)
            return f"{name} = t.TypedDict({name!r}, {{{items}, **more}}, closed=True)\n"
    items = ", ".join(f"{n!r}: {a}" for n, a in fields)
    return f"{name} = TypedDict({name!r}, {{{items}}}, extra_items={draw(ANNOTATIONS)})\n"


FAMILIES = {
    "TypedDict": [
        "class {name}(TypedDict{base}):",
        "class {name}(TypedDict{base}, total=False):",
        "class {name}(TypedDict{base}, closed=True):",
        "class {name}(TypedDict{base}, closed=False):",
        "class {name}(TypedDict{base}, extra_items={extra}):",
        "class {name}(TypedDict{base}, extra_items=ReadOnly[{extra}]):",
        "class {name}(TypedDict{base}, extra_items=Never):",
    ],
    "BaseModel": [
        "class {name}(BaseModel{base}):",
        "class {name}(BaseModel{base}, strict=True):",
        "class {name}(BaseModel{base}, extra='allow'):",
    ],
    "dataclass": [
        "@dataclass\nclass {name}{bases}:",
        "@pydantic.dataclasses.dataclass(config=ConfigDict(strict=True))\nclass {name}{bases}:",
    ],
}
SIMPLE = st.sampled_from(
    [
        "int",
        "str",
        "float",
        "bool",
        "object",
        "Any",
        "Never",
        "UserId",
        "Email",
        "Unknown",
        "int|None",
        "list[int]",
        "Literal['a']",
        "ReadOnly[int]",
        "NotRequired[str]",
        "Required[bool]",
        "Annotated[int,Field(default=1)]",
    ]
)


@st.composite
def families(draw: st.DrawFn) -> str:
    """Classes of one kind, each deriving from some of those before it."""
    headers = FAMILIES[draw(st.sampled_from(sorted(FAMILIES)))]
    out = []
    for i in range(draw(st.integers(2, 4))):
        parents = draw(st.lists(st.sampled_from([f"F{j}" for j in range(i)] or ["F0"]), max_size=2))
        header = draw(st.sampled_from(headers)).format(
            name=f"F{i}",
            base="".join(f", {parent}" for parent in parents),
            bases=f"({', '.join(parents)})" if parents else "",
            extra=draw(SIMPLE),
        )
        fields = draw(st.lists(st.tuples(st.sampled_from("abc"), SIMPLE, VALUES), max_size=3))
        body = draw(CONFIGS) + "".join(f"    {n}: {a}{v}\n" for n, a, v in fields)
        out.append(f"{header}\n{body or '    pass\n'}")
    return "".join(out)


@st.composite
def modules(draw: st.DrawFn) -> str:
    imports = draw(st.lists(st.sampled_from(IMPORTS), unique=True, min_size=len(IMPORTS) - 4))
    parts = draw(
        st.lists(
            st.one_of(DEFINITIONS.map("{}\n".format), classes(), functional(), families()),
            max_size=8,
        )
    )
    return "\n".join(imports) + "\n" + "".join(parts)


def parses(source: str) -> bool:
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        try:
            ast.parse(source)
        except SyntaxError:
            return False
    return True


def test_surrogate_in_a_string_annotation_is_declined() -> None:
    source = "from typing import Literal, TypedDict\nclass Row(TypedDict):\n    a: \"Literal['\\\\ud800']\"\n"
    assert type_definitions(source, None, VERSION) is None
