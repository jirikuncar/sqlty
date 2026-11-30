from sqlty import SQL

user_query = SQL[tuple[int, str, str | None]]("--sql\nSELECT id, name, email FROM users")
