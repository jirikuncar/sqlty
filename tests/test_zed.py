from __future__ import annotations

import tomllib
from pathlib import Path

import pytest

from tests.test_lsp import Server

ZED = Path(__file__).parent.parent / "editors" / "zed"
MANIFEST = tomllib.loads((ZED / "extension.toml").read_text())
SERVER = MANIFEST["language_servers"]["sqlty"]
QUERIES = {
    "Python": ("q.py", 'q = "--sql\\nSELECT 1"\n'),
    "SQL": ("queries/q.sql", "-- name: one\nSELECT 1;\n"),
    "TypeScript": ("q.ts", "const q = sql`SELECT 1`;\n"),
    "TSX": ("q.tsx", "const q = sql`SELECT 1`;\n"),
    "JavaScript": ("q.js", "const q = sql`SELECT 1`;\n"),
}


def language_id(language: str) -> str:
    return SERVER.get("language_ids", {}).get(language, language.lower())


@pytest.mark.parametrize("language", SERVER["languages"])
def test_the_server_highlights_each_language_under_its_zed_id(
    tmp_path: Path, language: str
) -> None:
    name, text = QUERIES[language]
    (tmp_path / "sqlty.toml").write_text('queries = "queries/"\n')
    (tmp_path / "queries").mkdir()
    uri = (tmp_path / name).as_uri()
    with Server(tmp_path) as server:
        server.start(tmp_path)
        server.open(uri, text, language_id(language))
        tokens = server.request("textDocument/semanticTokens/full", {"textDocument": {"uri": uri}})
        assert tokens["data"], language_id(language)


def test_typescript_and_javascript_start_only_when_named() -> None:
    assert SERVER["opt_in_languages"] == ["TypeScript", "TSX", "JavaScript"]


def test_the_extension_meets_the_registry_prerequisites() -> None:
    assert MANIFEST["id"] == "sqlty"
    assert (ZED / "LICENSE").read_text().startswith("MIT License")
    assert not (ZED / "bin").exists()
