from sqlty import SQL

from app.db import fetch_all
from app.fragments import COLUMNS, where
from legacy.models import Old

from .models import Alone, Nick, User

a = SQL[User]("--sql\nSELECT id, name FROM users")
b = fetch_all("SELECT nope FROM users", dict)
c = fetch_all("SELECT " + COLUMNS + " FROM users", dict)
d = fetch_all("SELECT id FROM users WHERE " + where(True), dict)
e = SQL[Nick]("--sql\nSELECT name AS nick FROM users")
f = SQL[Alone]("--sql\nSELECT name FROM users")
g = SQL[Old]("--sql\nSELECT id FROM users")
