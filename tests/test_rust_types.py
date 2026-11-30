"""Row types read in Rust (``sqlty._core.type_definitions``) across Python versions.

What ``check`` reads is frozen in ``tests/mdtest/types/``.
"""

from __future__ import annotations

import sys

from sqlty._core import type_definitions

VERSION = sys.version_info[:2]


def test_python_version() -> None:
    """A module is known in the Python versions that have it."""
    source = "import asynchat, annotationlib\nclass Row(TypedDict):\n    a: asynchat.async_chat\n    b: annotationlib.Format\n"
    old, new = (type_definitions(source, None, version) for version in ((3, 11), (3, 14)))
    assert old is not None and new is not None
    assert "a=<class 'asynchat.async_chat'>; b=None" in old[0]
    assert "a=None; b=<class 'annotationlib.Format'>" in new[0]


def test_surrogate_in_a_string_annotation_is_declined() -> None:
    source = "from typing import Literal, TypedDict\nclass Row(TypedDict):\n    a: \"Literal['\\\\ud800']\"\n"
    assert type_definitions(source, None, VERSION) is None


def test_a_closed_typeddict_reads_closed() -> None:
    source = "from typing import TypedDict\nclass Row(TypedDict, closed=True):\n    a: int\n"
    found = type_definitions(source, None, (3, 15))
    assert found is not None
    assert "openness: True None False None Row" in found[0]
