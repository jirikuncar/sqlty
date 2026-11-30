"""Tests that mypy, pyright, and ty all accept SQL[T] usage patterns.

Each test runs a type checker once on the files in tests/typechecks/ and asserts
zero errors. The reveal_type() calls verify the inferred types match.
"""

from __future__ import annotations

import re
import shutil
import subprocess
from pathlib import Path

import pytest

TYPECHECKS_DIR = Path(__file__).parent / "typechecks"
TYPECHECK_FILES = sorted(TYPECHECKS_DIR.glob("sql_*.py"))
FILES = [str(f) for f in TYPECHECK_FILES]


# --- mypy ---


def test_mypy() -> None:
    """mypy reports no errors on SQL[T] usage."""
    if not shutil.which("mypy"):
        pytest.skip("mypy not installed")
    result = subprocess.run(
        ["mypy", "--no-error-summary", *FILES],
        capture_output=True,
        text=True,
    )
    # Filter out "note:" lines (reveal_type output)
    errors = [line for line in result.stdout.splitlines() if ": error:" in line]
    assert not errors, "mypy errors:\n" + "\n".join(errors)


# --- pyright ---


def test_pyright() -> None:
    """pyright reports no errors on SQL[T] usage."""
    if not shutil.which("pyright"):
        pytest.skip("pyright not installed")
    result = subprocess.run(
        ["pyright", *FILES],
        capture_output=True,
        text=True,
    )
    assert "0 errors" in result.stdout, f"pyright output:\n{result.stdout}"


# --- ty ---


def test_ty() -> None:
    """ty reports no errors on SQL[T] usage."""
    if not shutil.which("ty"):
        pytest.skip("ty not installed")
    result = subprocess.run(
        ["ty", "check", "--project", str(Path(__file__).parent.parent), *FILES],
        capture_output=True,
        text=True,
    )
    # ty uses "error" prefix for errors; "warning" and "info" are fine
    errors = [line for line in result.stdout.splitlines() if line.startswith("error")]
    assert not errors, "ty errors:\n" + "\n".join(errors)


# --- SQL[UNTYPED] is not Any ---

MISUSE = TYPECHECKS_DIR / "untyped_misuse.py"


@pytest.mark.parametrize(
    ("checker", "command", "marker"),
    [
        ("mypy", ["mypy", "--no-error-summary"], ": error:"),
        ("pyright", ["pyright"], "- error:"),
        ("ty", ["ty", "check", "--project", str(TYPECHECKS_DIR.parent.parent)], "error["),
    ],
    ids=["mypy", "pyright", "ty"],
)
def test_untyped_row_rejected(checker: str, command: list[str], marker: str) -> None:
    """Every checker rejects an SQL[UNTYPED] row used as tuple[int]."""
    if not shutil.which(checker):
        pytest.skip(f"{checker} not installed")
    result = subprocess.run([*command, str(MISUSE)], capture_output=True, text=True)
    errors = [line for line in result.stdout.splitlines() if marker in line]
    assert len(errors) == 1 and "UNTYPED" in errors[0], result.stdout


# --- SQL[R, P] parameters ---

PARAMS_MISUSE = TYPECHECKS_DIR / "params_misuse.py"


@pytest.mark.parametrize(
    ("checker", "command", "line_number"),
    [
        ("mypy", ["mypy", "--no-error-summary"], r"\.py:(\d+): error:"),
        ("pyright", ["pyright"], r"\.py:(\d+):\d+ - error:"),
        (
            "ty",
            [
                "ty",
                "check",
                "--output-format",
                "concise",
                "--project",
                str(TYPECHECKS_DIR.parent.parent),
            ],
            r"\.py:(\d+):\d+: error",
        ),
    ],
    ids=["mypy", "pyright", "ty"],
)
def test_wrong_params_rejected(checker: str, command: list[str], line_number: str) -> None:
    """Each checker reports exactly the lines whose ``# error:`` comment names it."""
    lines = PARAMS_MISUSE.read_text().splitlines()
    expected = {
        n for n, line in enumerate(lines, 1) if checker in line.partition("# error:")[2].split()
    }
    result = subprocess.run([*command, str(PARAMS_MISUSE)], capture_output=True, text=True)
    assert {int(n) for n in re.findall(line_number, result.stdout)} == expected, result.stdout
