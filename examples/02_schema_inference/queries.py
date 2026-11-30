import decimal

from sqlty import SQL

user_query = SQL[tuple[int, str, str | None]]("--sql\nSELECT id, name, email FROM users")

order_query = SQL[tuple[int, int, decimal.Decimal, str | None]](
    "--sql\nSELECT id, user_id, total, status FROM orders"
)

mixed_query = SQL[tuple[int, str]]("--sql\nSELECT id, name::VARCHAR FROM users")
