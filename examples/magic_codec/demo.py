# coding: sqlty

import datetime

from sqlty import SQL

query1: SQL[tuple[int]] = """--sql
SELECT 1::INTEGER
"""

query2 = """--sql
SELECT id::INTEGER, name::TEXT
FROM users
"""

query3: SQL[tuple[int, str, datetime.datetime]] = """--sql
SELECT
    id::INTEGER,
    email::TEXT,
    created_at::TIMESTAMP
FROM users
WHERE active = true
"""


def main() -> None:
    print("Magic codec example")
    print(f"Query 1: {query1}", type(query1), repr(query1))
    print(f"Query 2: {query2}", type(query2), repr(query2))
    print(f"Query 3: {query3}", type(query3), repr(query3))


if __name__ == "__main__":
    main()
