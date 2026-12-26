from lib.sub.api import Row
from sqlty import SQL

q = SQL[Row]("--sql\nSELECT id FROM users")
