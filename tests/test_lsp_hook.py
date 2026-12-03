from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts" / "lsp.py"


def _hook(tool_input: dict[str, str], cache: Path, tool: str = "Bash") -> str | None:
    event = {"session_id": "s", "cwd": str(ROOT), "tool_name": tool, "tool_input": tool_input}
    done = subprocess.run(
        [sys.executable, str(SCRIPT), "hook"],
        input=json.dumps(event),
        capture_output=True,
        text=True,
        check=True,
        env=os.environ | {"XDG_CACHE_HOME": str(cache)},
    )
    return (
        json.loads(done.stdout)["hookSpecificOutput"]["permissionDecisionReason"]
        if done.stdout
        else None
    )


# fmt: off
@pytest.mark.parametrize(("tool", "tool_input"), [
    ("Grep", {"pattern": "fn check_source", "path": "rust/crates"}),
    ("Grep", {"pattern": "\\bBound\\b", "type": "py"}),
    ("Bash", {"command": "grep -rn 'def execute' src/"}),
    ("Bash", {"command": "rg -n analyze_params -C 3 rust/crates"}),
    ("Bash", {"command": "git grep -n 'func Analyze('"}),
    ("Bash", {"command": "scripts/lsp.py def Bound | head -30; grep -n Bound src/sqlty/drivers/psycopg.py"}),
    ("Bash", {"command": "cd rust && rg -n 'fn parse' crates 2>/dev/null | head"}),
])
# fmt: on
def test_a_symbol_search_in_source_is_sent_to_the_language_servers(
    tool: str, tool_input: dict[str, str], tmp_path: Path
) -> None:
    reason = _hook(tool_input, tmp_path, tool)
    assert reason is not None
    assert "scripts/lsp.py def" in reason


# fmt: off
@pytest.mark.parametrize(("tool", "tool_input"), [
    ("Grep", {"pattern": "check_source", "glob": "*.md"}),
    ("Grep", {"pattern": "TODO: fix"}),
    ("Bash", {"command": "rg -n Bound -t md"}),
    ("Bash", {"command": "git grep -n param-count-mismatch"}),
    ("Bash", {"command": "cargo test 2>&1 | grep FAILED"}),
    ("Bash", {"command": "grep -n analyze_query docs/reference/cli.md"}),
    ("Bash", {"command": "ls rust/crates"}),
    ("Bash", {"command": "grep -n '^func ' go/analyzer/*.go"}),
    ("Bash", {"command": "cargo test -p sqlty-sql 2>&1 | rg -n panicked"}),
    ("Bash", {"command": "grep -n panicked /tmp/out.log"}),
    ("Bash", {"command": "rg -n Statement ~/.cargo/registry/src/"}),
    ("Bash", {"command": "grep -rn dialect tests/mdtest"}),
    ("Grep", {"pattern": "Statement", "glob": "*.{md,txt}"}),
    ("Bash", {"command": "grep -rn mdtest rust --include=Cargo.toml"}),
])
# fmt: on
def test_a_text_search_passes(tool: str, tool_input: dict[str, str], tmp_path: Path) -> None:
    assert _hook(tool_input, tmp_path, tool) is None


def test_a_repeated_symbol_search_passes(tmp_path: Path) -> None:
    search = {"command": "rg -n analyze_select rust"}
    assert _hook(search, tmp_path) is not None
    assert _hook(search, tmp_path) is None


def test_a_name_no_server_knows_is_not_found() -> None:
    done = subprocess.run([sys.executable, str(SCRIPT), "def", "path/nowhere.txt:zz"], capture_output=True, text=True)
    assert done.returncode == 1
