from sqlty import SQL

from app.models import Nick

h = SQL[Nick]("--sql\nSELECT nick FROM users")
