from __future__ import annotations

import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT))

import psycopg  # noqa: E402

from sqlty import core  # noqa: E402

TARGET = ROOT / "rust/crates/sqlty-sql/rules/postgres/records.rows.toml"
READ_ELSEWHERE = {
    "json_each",
    "json_each_text",
    "jsonb_each",
    "jsonb_each_text",
    "unnest",
    "pg_input_error_info",
}
QUERY = """
SELECT p.proname, p.proretset,
       array_agg(format_type(t.type, NULL) ORDER BY t.n),
       array_agg(p.proargnames[t.n] ORDER BY t.n)
FROM pg_proc p,
     unnest(p.proallargtypes, p.proargmodes) WITH ORDINALITY AS t(type, mode, n)
WHERE p.pronamespace = 'pg_catalog'::regnamespace
  AND p.prorettype = 'record'::regtype
  AND p.proname NOT LIKE '\\_%'
  AND t.mode IN ('o', 'b', 't')
GROUP BY p.oid, p.proname, p.proretset
ORDER BY p.proname
"""


def sql_type(pg_type: str) -> str | None:
    columns = core.analyze_select(f"SELECT NULL::{pg_type} AS x", dialect="postgres")
    return columns[0].sql_type if columns else None


def main() -> None:
    with psycopg.connect(os.environ["SQLTY_PG_DSN"]) as conn:
        version = conn.execute("SHOW server_version").fetchone()[0]  # type: ignore[index]
        rows = conn.execute(QUERY).fetchall()
    overloads: dict[str, set[tuple[bool, tuple[tuple[str, str], ...]]]] = {}
    for name, is_set, types, names in rows:
        if name not in READ_ELSEWHERE:
            overloads.setdefault(name, set()).add((is_set, tuple(zip(names, types, strict=True))))
    entries = []
    for name, shapes in sorted(overloads.items()):
        if len(shapes) != 1:
            continue
        is_set, columns = shapes.pop()
        typed = [(column, sql_type(pg_type)) for column, pg_type in columns]
        if any(sql is None for _, sql in typed):
            continue
        row = ", ".join(f"{column} {sql}?" for column, sql in typed)
        setof = "SETOF " if is_set else ""
        entries.append(f"    '{name.upper()}(_...) -> {setof}ROW({row})',\n")
    TARGET.write_text(
        "# Generated from `pg_proc` by `scripts/compat/pg_record_functions.py`; do not edit.\n\n"
        f'reference = "PostgreSQL {version.split(".")[0]}, the OUT parameters of `pg_proc`"\n'
        'dialects = ["postgres"]\n'
        f"signatures = [\n{''.join(entries)}]\n"
    )


if __name__ == "__main__":
    main()
