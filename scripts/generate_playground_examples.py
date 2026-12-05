from __future__ import annotations

import json
import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "docs" / "assets" / "playground" / "examples.json"


def main() -> None:
    examples = []
    for project in sorted(ROOT.glob("examples/[0-9]*/")):
        pyproject = project / "pyproject.toml"
        tool = tomllib.loads(pyproject.read_text())["tool"]["sqlty"] if pyproject.exists() else {}
        config = [
            f"{key} = {json.dumps(tool[key])}"
            for key in ("dialect", "driver", "import-style", "param-types")
            if key in tool
        ]
        for table in ("rules", "types"):
            if entries := tool.get(table):
                config += [
                    "",
                    f"[{table}]",
                    *(f"{_key(key)} = {json.dumps(value)}" for key, value in entries.items()),
                ]
        schema = project / "schema.sql"
        examples.append(
            {
                "name": (project / "README.md").read_text().splitlines()[0].removeprefix("# "),
                "source": (project / "queries.py").read_text(),
                "schema": schema.read_text() if schema.exists() else "",
                "dialect": tool.get("dialect", "postgres"),
                "config": "\n".join(config) + "\n" if config else "",
            }
        )
    OUTPUT.write_text(json.dumps(examples, indent=2) + "\n")


def _key(key: str) -> str:
    return key if re.fullmatch(r"[A-Za-z0-9_-]+", key) else json.dumps(key)


if __name__ == "__main__":
    main()
