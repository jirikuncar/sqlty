from sqlty import SQL

user_query = SQL[tuple[int, str]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")

count_query = SQL[tuple[int]]("--sql\nSELECT COUNT(*)::INTEGER FROM users")

active_query = SQL[tuple[str, bool]]("--sql\nSELECT email::TEXT, active::BOOLEAN FROM users")
