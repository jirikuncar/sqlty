from sqlty import SQL

from lib.models import Item

i = SQL[Item]("--sql\nSELECT id FROM users")
