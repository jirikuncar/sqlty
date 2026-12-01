# CRUD without an ORM

One `GET /users/{id}` and one `POST /users` per app, each endpoint one typed SQL query sent
through the driver, next to the ORMs most projects in that language reach for. Each app is one
file on the web framework usual for its language, and every app in a language uses the same
one, so the data layer is the only difference. Languages are not compared with each other.

| Language | sqlty way | Compared with |
|----------|-----------|---------------|
| Python, FastAPI | [`SQL[R, P]`](python/app_sqlty.py) with psycopg 3.3 | [SQLAlchemy 2.1 ORM](python/app_sqlalchemy.py), [SQLModel 0.0.50](python/app_sqlmodel.py) |
| TypeScript, Fastify | [`sql<Row[]>`](typescript/app_sqlty.ts) with postgres.js 3.4, row types from the [ESLint plugin](../../docs/recipes/eslint.md) | [Prisma 7.10](typescript/app_prisma.ts), [TypeORM 1.1](typescript/app_typeorm.ts), [Drizzle 0.45](typescript/app_drizzle.ts) (all on pg 8) |
| Go, `net/http` | [`sqlty.SQL[R, P]`](go/sqlty/main.go) with pgx 5 and `pgxq` | [GORM 1.31](go/gorm/main.go), [ent 0.14](go/ent/main.go) (both on pgx 5) |

`sqlty check`, `eslint` and `go vet -vettool=sqlty-vet` check each query and its row type
against [`schema.sql`](schema.sql) without a database.

## Results

Median of 5 runs, each 10,000 requests (half `POST`, half `GET` of a random seeded row) after
2,000 warm-up requests, one client sending one request at a time over a kept-alive connection.
PostgreSQL 16 on the same 4-core Intel Xeon 2.1 GHz cloud VM; Python 3.14 with uvicorn,
Node.js 22.23 (runs `.ts` files directly), Go 1.25.

| Language | App | App CPU per request | Postgres CPU per request | RSS after the run | p50 latency |
|----------|-----|--------------------:|-------------------------:|------------------:|------------:|
| Python | sqlty + psycopg | **1,022 µs** | **133 µs** | **61.8 MiB** | **1,466 µs** |
| Python | SQLAlchemy | 1,692 µs | 287 µs | 86.2 MiB | 2,392 µs |
| Python | SQLModel | 1,730 µs | 290 µs | 86.7 MiB | 2,436 µs |
| TypeScript | sqlty + postgres.js | **210 µs** | **92 µs** | **114.4 MiB** | **478 µs** |
| TypeScript | Prisma | 480 µs | 196 µs | 171.8 MiB | 876 µs |
| TypeScript | TypeORM | 440 µs | 196 µs | 135.2 MiB | 797 µs |
| TypeScript | Drizzle | 369 µs | 186 µs | 131.6 MiB | 780 µs |
| Go | sqlty + pgx | **220 µs** | **98 µs** | **16.8 MiB** | **407 µs** |
| Go | GORM | 353 µs | 138 µs | 20.0 MiB | 552 µs |
| Go | ent | 278 µs | 102 µs | 22.7 MiB | 481 µs |

App CPU includes the framework and JSON. Postgres CPU is all server processes. Raw numbers:
[`results.json`](results.json). Runs of the same app differ by up to about 10%.

- **Python**: FastAPI and uvicorn take most of each request, and the ORMs add about 700 µs on
  top: 1.7 times the CPU and 1.4 times the memory. Each ORM request is three round trips
  (`BEGIN`, the query, `COMMIT` or `ROLLBACK`) where psycopg in autocommit mode sends one, and
  SQLAlchemy sends its statements unprepared, while psycopg prepares a query after its fifth run.
- **TypeScript**: the ORMs use 1.8 (Drizzle) to 2.3 (Prisma) times the CPU, and Prisma 1.5 times
  the memory. postgres.js prepares each query once; pg parses it on every request. TypeORM also
  wraps each insert in a transaction.
- **Go**: GORM uses 1.6 times the CPU and wraps each insert in a transaction. ent uses 1.3 times
  the CPU and memory, and generates about 3,700 lines of Go for one table.

## Run it

PostgreSQL with a `crud` database, its URL in `DATABASE_URL`:

```bash
export DATABASE_URL=postgresql://postgres@127.0.0.1:54331/crud
psql "$DATABASE_URL" -f examples/crud/schema.sql
cd examples/crud/typescript && pnpm install && pnpm exec prisma generate && cd -
cd examples/crud/go && for app in sqlty gorm ent; do go build -o bin/$app ./$app; done && cd -
python3 examples/crud/bench.py            # or: bench.py python --runs 3
```

Each app also runs on its own, port first: `uv run app_sqlty.py 8000` (the dependencies are in
the script), `node app_sqlty.ts 8000`, `go run ./sqlty 8000`.

Check the queries (the ESLint plugin comes from this repository until it is on npm, so run
`make wasm` and `cd npm && npm ci` first):

```bash
cd examples/crud/python && uvx sqlty check .
cd examples/crud/typescript && pnpm exec eslint .
cd examples/crud/go && go vet -vettool=$(which sqlty-vet) ./sqlty
```
