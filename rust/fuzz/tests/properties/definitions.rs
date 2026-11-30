//! Modules of type definitions: imports of typing, pydantic and the standard library, then
//! aliases, `NewType`s and classes of every kind (`TypedDict`, `NamedTuple`, dataclasses,
//! pydantic models, protocols) deriving from one another, with nested annotations. Other
//! properties check queries against them.

use crate::draw::Draw;

pub const IMPORTS: &[&str] = &[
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
];
const ATOMS: &[&str] = &[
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
];
const WRAPS: &[&str] = &[
    "Optional[{}]",
    "Opt[{}]",
    "t.Optional[{}]",
    "list[{}]",
    "List[{}]",
    "set[{}]",
    "tuple[{}, ...]",
    "Annotated[{}, 1]",
    "Annotated[{}, Field(default=1)]",
    "Annotated[{}, Field(strict=True), Strict(False)]",
    "Annotated[{}, Field(alias='al')]",
    "ReadOnly[{}]",
    "Required[{}]",
    "NotRequired[{}]",
    "ClassVar[{}]",
    "({})",
    "{} | {}",
    "Union[{}, {}]",
    "dict[{}, {}]",
];

/// A Python string literal of `text`, as `repr` writes it.
pub fn repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn nested(d: &mut Draw<'_>, leaves: &mut usize) -> String {
    if *leaves <= 1 || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return d.pick(ATOMS).to_string();
    }
    match d.int(0, WRAPS.len() + 1) {
        i if i < WRAPS.len() => {
            let wrap = WRAPS[i];
            let first = nested(d, leaves);
            if wrap.matches("{}").count() == 2 {
                let second = nested(d, leaves);
                wrap.replacen("{}", &first, 1).replacen("{}", &second, 1)
            } else {
                wrap.replace("{}", &first)
            }
        }
        i if i == WRAPS.len() => {
            let (first, second) = (nested(d, leaves), nested(d, leaves));
            format!("tuple[{first}, {second}]")
        }
        _ => repr(&nested(d, leaves)),
    }
}

/// An annotation of up to five leaves.
pub fn annotation(d: &mut Draw<'_>) -> String {
    nested(d, &mut 5)
}

const DEFINITIONS: &[&str] = &[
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
];
const ALIASES: &[&str] = &[
    "Tag = NewType('Tag', {})",
    "A1 = {}",
    "type A2 = {}",
    "A3: TypeAlias = {}",
    "A3: t.TypeAlias = {}",
];

fn definition(d: &mut Draw<'_>) -> String {
    if d.bool() {
        d.pick(DEFINITIONS).to_string()
    } else {
        d.pick(ALIASES).replace("{}", &annotation(d))
    }
}

const VALUES: &[&str] = &[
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
];
const FIELD_NAMES: &[&str] = &["a", "b", "c", "d", "_private", "_", "model_config"];
const HEADERS: &[&str] = &[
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
    "@pydantic_dataclass(config={'strict': True, 'extra': 'allow'})\nclass {name}{bases}:",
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
];
const CONFIGS: &[&str] = &[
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
];
pub const CLASS_NAMES: &[&str] = &["Row", "Base", "Mid", "Leaf", "Other"];

fn header(header: &str, name: &str, parents: &[String], extra: &str) -> String {
    let base: String = parents.iter().map(|p| format!(", {p}")).collect();
    let bases = if parents.is_empty() {
        String::new()
    } else {
        format!("({})", parents.join(", "))
    };
    header
        .replace("{name}", name)
        .replace("{base}", &base)
        .replace("{bases}", &bases)
        .replace("{extra}", extra)
}

fn class(d: &mut Draw<'_>) -> String {
    let name = d.pick(CLASS_NAMES);
    let parents = d.list(0, 2, |d| d.pick(CLASS_NAMES).to_string());
    let extra = annotation(d);
    let head = header(d.pick(HEADERS), name, &parents, &extra);
    let fields = d.list(0, 4, |d| {
        let (name, annotation) = (d.pick(FIELD_NAMES), annotation(d));
        format!("    {name}: {annotation}{}\n", d.pick(VALUES))
    });
    let body = d.pick(CONFIGS).to_string() + &fields.concat();
    let text = format!(
        "{head}\n{}",
        if body.is_empty() { "    pass\n" } else { &body }
    );
    let indented = |head: &str| {
        head.to_string()
            + &text
                .lines()
                .map(|l| format!("    {l}\n"))
                .collect::<String>()
    };
    match d.int(0, 9) {
        0 => indented("def scope():\n"),
        1 => indented("if flag:\n"),
        _ => text,
    }
}

fn functional(d: &mut Draw<'_>) -> String {
    let name = d.pick(CLASS_NAMES);
    let fields = d.list(0, 3, |d| (d.pick(&["a", "b", "c"]), annotation(d)));
    let items = |pair: fn(&str, &str) -> String| {
        fields
            .iter()
            .map(|(n, a)| pair(n, a))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match d.int(0, 3) {
        0 => {
            let items = items(|n, a| format!("('{n}', {a})"));
            format!("{name} = NamedTuple('{name}', [{items}])\n")
        }
        1 => {
            let items = items(|n, a| format!("'{n}': {a}"));
            format!("{name} = TypedDict('{name}', {{{items}}}, total=False)\n")
        }
        2 => {
            let items = items(|n, a| format!("'{n}': {a}"));
            format!("{name} = t.TypedDict('{name}', {{{items}, **more}}, closed=True)\n")
        }
        _ => {
            let items = items(|n, a| format!("'{n}': {a}"));
            let extra = annotation(d);
            format!("{name} = TypedDict('{name}', {{{items}}}, extra_items={extra})\n")
        }
    }
}

const FAMILIES: [&[&str]; 3] = [
    &[
        "@dataclass\nclass {name}{bases}:",
        "@pydantic.dataclasses.dataclass(config=ConfigDict(strict=True))\nclass {name}{bases}:",
    ],
    &[
        "class {name}(BaseModel{base}):",
        "class {name}(BaseModel{base}, strict=True):",
        "class {name}(BaseModel{base}, extra='allow'):",
    ],
    &[
        "class {name}(TypedDict{base}):",
        "class {name}(TypedDict{base}, total=False):",
        "class {name}(TypedDict{base}, closed=True):",
        "class {name}(TypedDict{base}, closed=False):",
        "class {name}(TypedDict{base}, extra_items={extra}):",
        "class {name}(TypedDict{base}, extra_items=ReadOnly[{extra}]):",
        "class {name}(TypedDict{base}, extra_items=Never):",
    ],
];
const SIMPLE: &[&str] = &[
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
];

/// Classes `F0`, `F1`, ... of one kind, each deriving from some of those before it.
fn family(d: &mut Draw<'_>) -> String {
    let headers = d.pick(&FAMILIES);
    let mut out = String::new();
    for i in 0..d.int(2, 4) {
        let names: Vec<String> = (0..i.max(1)).map(|j| format!("F{j}")).collect();
        let parents = d.list(0, 2, |d| d.pick(&names));
        let head = header(d.pick(headers), &format!("F{i}"), &parents, d.pick(SIMPLE));
        let fields = d.list(0, 3, |d| {
            let (name, annotation) = (d.pick(&["a", "b", "c"]), d.pick(SIMPLE));
            format!("    {name}: {annotation}{}\n", d.pick(VALUES))
        });
        let body = d.pick(CONFIGS).to_string() + &fields.concat();
        out += &format!(
            "{head}\n{}",
            if body.is_empty() { "    pass\n" } else { &body }
        );
    }
    out
}

/// All but up to four of [`IMPORTS`], then up to eight definitions, classes and families.
pub fn module(d: &mut Draw<'_>) -> String {
    let imports = d.subset(IMPORTS, IMPORTS.len() - 4, IMPORTS.len());
    let parts = d.list(0, 8, |d| match d.int(0, 3) {
        0 => definition(d) + "\n",
        1 => class(d),
        2 => functional(d),
        _ => family(d),
    });
    imports.join("\n") + "\n" + &parts.concat()
}
