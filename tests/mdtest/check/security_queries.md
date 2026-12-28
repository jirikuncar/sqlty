# Lint: queries that reach past the database or change their privileges

`server-access`, `set-role` and `weak-credential-hash` judge every PostgreSQL query,
with or without a schema.

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
security = "warn"
```

## Server access

```python
from sqlty import SQL

# error: [server-access] "`dblink_exec` reaches the server's files or other databases with the privileges of the database: do it in the application, which the database's privileges do not cover"
a = SQL("--sql\nSELECT public.dblink_exec('host=x', 'DELETE FROM t')")
# error: [server-access] "`lo_export` reaches the server's files or other databases with the privileges of the database: do it in the application, which the database's privileges do not cover"
b = SQL("--sql\nSELECT lo_export(42, '/tmp/out')")
# error: [server-access] "`COPY` reads or writes a file on the database server, with the privileges of the database: copy `FROM STDIN` or `TO STDOUT` through the driver"
c = SQL("--sql\nCOPY (SELECT 1) TO '/tmp/out.csv'")
d = SQL("--sql\nCOPY (SELECT id FROM users) TO STDOUT")
e = SQL("--sql\nSELECT pg_sleep(1)")
f = SQL("--sql\nSELECT program FROM copies")
# error: [server-access] "`dblink` reaches the server's files or other databases with the privileges of the database: do it in the application, which the database's privileges do not cover"
g = SQL("--sql\nSELECT * FROM dblink('dbname=x', 'SELECT id FROM t') AS t(id int)")
# error: [server-access] "`pg_ls_dir` reaches the server's files or other databases with the privileges of the database: do it in the application, which the database's privileges do not cover"
h = SQL("--sql\nSELECT name FROM pg_ls_dir('.') AS name")
# error: [server-access]
i = SQL("--sql\nSELECT name FROM users, LATERAL pg_catalog.pg_ls_dir(home) AS name")
# error: [server-access] "`COPY` runs a program on the database server, with the privileges of the database: copy `FROM STDIN` or `TO STDOUT` through the driver"
j = SQL("--sql\nCOPY users FROM PROGRAM 'cat /tmp/x' WITH (FORMAT csv)")
```

## Role changes

```python
from sqlty import SQL

# error: [set-role] "`SET SESSION ROLE admin` changes the privileges of every later query on the connection, including those of other requests that reuse it: connect as the role, or `SET LOCAL ROLE` inside a transaction"
a = SQL("--sql\nSET SESSION ROLE admin")
# error: [set-role] "`SET SESSION AUTHORIZATION admin` changes the privileges of every later query on the connection, including those of other requests that reuse it: connect as the role, or `SET LOCAL ROLE` inside a transaction"
b = SQL("--sql\nSET SESSION AUTHORIZATION admin")
c = SQL("--sql\nSET SESSION AUTHORIZATION DEFAULT")
d = SQL("--sql\nSET ROLE NONE")
e = SQL("--sql\nRESET ROLE")
f = SQL("--sql\nSELECT role FROM members")
# error: [set-role] "`SET role = admin` changes the privileges of every later query on the connection, including those of other requests that reuse it: connect as the role, or `SET LOCAL ROLE` inside a transaction"
g = SQL("--sql\nSET role = admin")
h = SQL("--sql\nSET LOCAL role = admin")
# error: [set-role] "`set_config('role', ..., false)` changes the privileges of every later query on the connection, including those of other requests that reuse it: connect as the role, or pass `true` to scope it to the transaction"
i = SQL("--sql\nSELECT set_config('role', %s, false)")
j = SQL("--sql\nSELECT set_config('role', %s, true)")
k = SQL("--sql\nSELECT set_config('app.user', %s, false)")
m = SQL("--sql\nSET role = NONE")
o = SQL("--sql\nSET role = DEFAULT")
# error: [set-role]
s = SQL("--sql\nSET role = %s")
# error: [set-role]
t = SQL("--sql\nSET role = E'admin'")
# error: [set-role]
u = SQL("--sql\nSET ROLE \"My Role\"")
p = SQL("--sql\nSET app.role = 'admin'")
# error: [set-role]
r = SQL("--sql\nSET SESSION \"role\" = 'My Role'")
# error: [set-role] "`set_config('role', ..., false)` changes the privileges of every later query on the connection, including those of other requests that reuse it: connect as the role, or pass `true` to scope it to the transaction"
n = SQL("--sql\nSELECT * FROM set_config('role', concat('a', 'b'), false)")
```

## Weak hashes of credentials

```python
from sqlty import SQL

# error: [weak-credential-hash] "`password` is written as `md5()`, which a GPU reverses for most passwords in hours: hash it with `crypt(..., gen_salt('bf'))` or in the application with Argon2 or bcrypt"
a = SQL("--sql\nUPDATE users SET password = md5(%s) WHERE id = %s")
# error: [weak-credential-hash] "`password` is written as `digest(..., 'sha1')`, which a GPU reverses for most passwords in hours: hash it with `crypt(..., gen_salt('bf'))` or in the application with Argon2 or bcrypt"
b = SQL("--sql\nINSERT INTO users (id, password) VALUES (%s, encode(digest(%s, 'sha1'), 'hex'))")
# error: [weak-credential-hash] "`u.passwd` is compared with `sha1()`, which a GPU reverses for most passwords in hours: hash it with `crypt(..., gen_salt('bf'))` or in the application with Argon2 or bcrypt"
c = SQL("--sql\nSELECT id FROM users AS u WHERE sha1(%s) <> u.passwd")
d = SQL("--sql\nSELECT id FROM users WHERE email_md5 = md5(%s)")
e = SQL("--sql\nSELECT id FROM users WHERE password = digest(%s, 'sha256')")
f = SQL("--sql\nINSERT INTO users SELECT md5(%s)")
g = SQL("--sql\nUPDATE users SET secretary_id = md5(%s) WHERE id = %s")
```

A hash is found at any depth, once for each comparison or written column.

```python
from sqlty import SQL

# error: [weak-credential-hash] "`password` is compared with `md5()`, which a GPU reverses for most passwords in hours: hash it with `crypt(..., gen_salt('bf'))` or in the application with Argon2 or bcrypt"
# error: [server-access]
a = SQL("--sql\nSELECT id FROM users WHERE password = coalesce(pg_read_file('x'), upper(md5(sha1(%s))))")
# error: [weak-credential-hash] "`passwd` is compared with `sha1()`, which a GPU reverses for most passwords in hours: hash it with `crypt(..., gen_salt('bf'))` or in the application with Argon2 or bcrypt"
# error: [weak-credential-hash] "`old_password` is compared with `sha1()`, which a GPU reverses for most passwords in hours: hash it with `crypt(..., gen_salt('bf'))` or in the application with Argon2 or bcrypt"
b = SQL("--sql\nSELECT id FROM users WHERE (old_password = sha1(%s)) = passwd")
c = SQL("--sql\nSELECT md5(name) FROM users WHERE password = %s AND email <> md5(%s)")
d = SQL("--sql\nSELECT id FROM password_resets AS p WHERE p.id = md5(%s)")
# error: [weak-credential-hash]
e = SQL("--sql\nWITH w AS (UPDATE users SET (name, password) = (%s, MD5(%s)) WHERE id = 1 RETURNING id) SELECT id FROM w")
```

## Other dialects

```toml
[tool.sqlty]
dialect = "mysql"
```

```python
from sqlty import SQL

# error:
a = SQL("-- sql\nSET ROLE admin")
```
