from lib.hidden.rows import Row
from sqlty import SQL

q = SQL[Row]("--sql\nSELECT id FROM users")
