import datetime

import psycopg.types.range

from sqlty import SQL

bookings = SQL[tuple[int, str, psycopg.types.range.Range[datetime.datetime]]]("""--sql
SELECT id, room, during FROM bookings""")

first_nights = SQL[tuple[int, datetime.date | None]]("""--sql
SELECT id, lower(nights) FROM bookings""")
