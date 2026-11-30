from sqlty import SQL as Q

q = Q[tuple[int, str]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
