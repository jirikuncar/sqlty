---
title: "CRUD without an ORM"
description: "Build CRUD endpoints on raw SQL and dataclasses (Raw+DC) with typed rows checked against your schema, and what it saves in CPU and memory against ORMs."
---

# CRUD without an ORM

In [Raw+DC: The ORM pattern of 2026?][raw-dc], Michael Kennedy writes that "after 25+
years championing ORMs, I've switched to raw database queries paired with Python
dataclasses." He calls it the **Raw+DC pattern** and sums it up as "better AI coding
assistance, fewer aging dependencies, comparable or better performance, and type safety where
it counts."

His examples use MongoDB and `pymongo`. With SQL the case is stronger, because SQL is the more
common query language. But the dataclass then has to match the columns of each query by hand,
and nothing checks that it does. sqlty closes that gap: it reads each query and your schema
and reports where the row type and the SQL disagree, with no database.

## The case for Raw+DC

### AI assistants know the query language

Kennedy's argument starts from a rule: "AI coding works best for extremely popular languages,
tools, and platforms." His evidence is download counts: `pymongo` is "53x times more popular"
than the Beanie ODM on PyPI. SQL is older and more common than any ORM API built on it, so an
assistant writes it with fewer mistakes than an ORM's query methods.

What an assistant can't know is your schema. `sqlty check` gives it a check that needs no
database in its sandbox: the wrong column, its line and the fix
([agent use](../recipes/agents.md)).

### Type safety where it counts

Kennedy keeps types at the edge: the data access layer converts results to dataclasses where
the types help and keeps basic queries as single values, which he says gets "almost all the
benefits of a full ORM without many of the drawbacks."

He expects one objection: "You've just built a worse ORM by hand!" The hand-written part is
the risk: a dataclass that says `name: str` for a nullable column passes every type checker,
and a `None` reaches code that expects a string. With `SQL[User]`, `sqlty check` compares the dataclass with the query:

```text
app.py:31: [nullable-mismatch] User.name is str but query column 'name' can be NULL
```

### Fewer dependencies that age

Kennedy warns that some ORMs "just start to fade into obscurity due to neglect." Raw queries
age with the database: "Working closer to the DB means you only really go into unmaintained
mode if the DB itself does." With sqlty the runtime
dependency is `SQL[T]`, a `str` subclass that every driver accepts as is, and the checks run
in CI and the editor, not in production.

### Performance

Kennedy reports that "the Raw+DC pattern is as fast as pure raw queries and significantly
faster than ORMs for large datasets." He adds a caveat: "Performance comparisons are always
fraught with pitfalls."

The [CRUD examples][examples] measure single-row requests, the common case for a web API:
one `GET` and one `POST` per app, each app one file on its language's usual web framework.
Median app CPU per request, against the sqlty way in the same language:

| Language | sqlty way | ORMs |
|----------|-----------|------|
| Python, FastAPI | 1,022 µs (psycopg) | SQLAlchemy 1.7x, SQLModel 1.7x |
| TypeScript, Fastify | 210 µs (postgres.js) | Drizzle 1.8x, TypeORM 2.1x, Prisma 2.3x |
| Go, `net/http` | 220 µs (pgx) | `ent` 1.3x, GORM 1.6x |

Part of the gap is round trips. SQLAlchemy and SQLModel wrap every request in `BEGIN` and
`COMMIT` or `ROLLBACK`, GORM and TypeORM every insert, and SQLAlchemy and the TypeScript ORMs
on `pg` send each query unprepared. The [examples README][examples] has memory, Postgres CPU
and latency.

## A CRUD app with typed SQL

One FastAPI file, run with `uv run app.py 8000`. The dependencies are in the script header,
and the configuration names the schema:

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    name TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

```python
# /// script
# requires-python = ">=3.14"
# dependencies = ["fastapi>=0.120", "psycopg[binary]>=3.3", "sqlty>=0.9", "uvicorn>=0.38"]
# ///
import datetime
import os
import sys
from dataclasses import dataclass

import psycopg
import uvicorn
from fastapi import FastAPI, HTTPException
from pydantic import BaseModel
from sqlty import SQL
from sqlty.drivers.psycopg import execute


@dataclass
class User:
    id: int
    email: str
    name: str | None
    created_at: datetime.datetime


class NewUser(BaseModel):
    email: str
    name: str | None = None


get_user_query = SQL[User, tuple[int]](
    "--sql\nSELECT id, email, name, created_at FROM users WHERE id = %s"
)
add_user_query = SQL[User, tuple[str, str | None]](
    "--sql\nINSERT INTO users (email, name) VALUES (%s, %s) RETURNING id, email, name, created_at"
)

conn = psycopg.connect(os.environ["DATABASE_URL"], autocommit=True)
app = FastAPI()


@app.get("/users/{user_id}")
def get_user(user_id: int) -> User:
    if user := execute(conn, get_user_query, (user_id,)).fetchone():
        return user
    raise HTTPException(404)


@app.post("/users", status_code=201)
def add_user(body: NewUser) -> User | None:
    return execute(conn, add_user_query, (body.email, body.name)).fetchone()


if __name__ == "__main__":
    uvicorn.run(app, port=int(sys.argv[1]), log_level="warning", access_log=False)
# error:
```

- `execute` builds a `User` from each row ([psycopg](psycopg.md)), so the endpoints return
  dataclasses, and FastAPI turns them into JSON.
- `SQL[User, tuple[int]]` types the parameters too: pass the wrong value and the type checker
  reports it. The values go to the driver as parameters, never into the SQL string, which
  Kennedy's warning asks for: "always use safe query practices when using user input."
- `sqlty check .` compares each query with `User` and its parameters with the schema.

TypeScript and Go get the same check: `sql<Row[]>` tagged templates with the
[ESLint plugin](../recipes/eslint.md), and `sqlty.SQL[R, P]` with `go vet`
([Go](../recipes/go.md)).

## When to keep the ORM

An ORM still earns its place when the code leans on what only it does: loading relationships
across tables into object graphs, tracking changes in a unit of work, or generating
migrations from models. sqlty works next to one, one query at a time
([Drivers and ORMs](drivers-and-orms.md)).

## Sources

- Michael Kennedy, [Raw+DC: The ORM pattern of 2026?][raw-dc], February 9, 2026, and its
  [benchmark code](https://github.com/mikeckennedy/orm-vs-raw-mongo).
- [CRUD examples and benchmarks][examples]: Python 3.14, Node.js 22.23 and Go 1.25 with
  PostgreSQL 16, medians of 5 runs of 10,000 requests.

[raw-dc]: https://mkennedy.codes/posts/raw-dc-the-orm-pattern-of-2026/
[examples]: https://github.com/jirikuncar/sqlty/tree/main/examples/crud
