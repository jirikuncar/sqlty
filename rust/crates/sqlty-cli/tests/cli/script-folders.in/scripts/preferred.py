from email.rows import Row as Email
from my.lib.rows import Row as Dotted
from plain.rows import Row as Plain
from sqlty import SQL

a = SQL[Email]("--sql\nSELECT id FROM users")
b = SQL[Dotted]("--sql\nSELECT id FROM users")
c = SQL[Plain]("--sql\nSELECT id FROM users")
