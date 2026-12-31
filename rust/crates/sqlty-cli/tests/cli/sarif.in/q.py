from sqlty import SQL

é = SQL[tuple[str]]("""--sql
SELECT id FROM users""")
