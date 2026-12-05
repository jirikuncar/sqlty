from sqlty import SQL

one = SQL[tuple[int]]("""--sql
SELECT nope FROM users""")
many = SQL[tuple[str]]("""--sql
SELECT id
FROM users
JOIN orders ON orders.user_id = users.id""")
dynamic = f"""--sql
SELECT
	id,
	email
FROM users
WHERE id = {1}
ORDER BY id
LIMIT 10"""
at = SQL[tuple[str]]("""--sql
SELECT at FROM events""")
