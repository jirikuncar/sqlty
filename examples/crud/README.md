# CRUD without an ORM

One `GET /users/{id}` and one `POST /users` per app, each endpoint one typed SQL query sent
through the driver, next to the ORM or query builder most projects in that language reach for.
Every app in a language shares the HTTP layer from the standard library, so the data layer is
the only difference. Languages are not compared with each other.

| Language | sqlty way | Compared with |
|----------|-----------|---------------|
| Python | [`SQL[R, P]`](python/app_sqlty.py) with psycopg 3.3 | [SQLAlchemy 2.1 ORM](python/app_sqlalchemy.py), [SQLModel 0.0.50](python/app_sqlmodel.py) |
| TypeScript | [`sql<Row[]>`](node/app_sqlty.ts) with postgres.js 3.4, row types from the [ESLint plugin](../../docs/recipes/eslint.md) | [Kysely 0.29](node/app_kysely.ts), [Prisma 7.10](node/app_prisma.ts) (both on pg 8) |
| Go | [`sqlty.SQL[R, P]`](go/sqlty/main.go) with pgx 5 and `pgxq` | [sqlc 1.31](go/sqlc/main.go) (generated, pgx 5), [GORM 1.31](go/gorm/main.go) |

`sqlty check`, `eslint` and `go vet -vettool=sqlty-vet` check each query and its row type
against [`schema.sql`](schema.sql) without a database.

## Results

Median of 5 runs, each 10,000 requests (half `POST`, half `GET` of a random seeded row) after
2,000 warm-up requests, one client sending one request at a time over a kept-alive connection.
PostgreSQL 16 on the same 4-core Intel Xeon 2.1 GHz cloud VM; Python 3.14, Node.js 22.23 (runs `.ts` files directly), Go 1.25.

| Language | App | App CPU per request | Postgres CPU per request | RSS after the run | p50 latency |
|----------|-----|--------------------:|-------------------------:|------------------:|------------:|
| Python | sqlty + psycopg | **289 µs** | **116 µs** | **38.6 MiB** | **679 µs** |
| Python | SQLAlchemy | 887 µs | 281 µs | 64.5 MiB | 1,563 µs |
| Python | SQLModel | 972 µs | 298 µs | 74.3 MiB | 1,681 µs |
| TypeScript | sqlty + postgres.js | **224 µs** | **108 µs** | **115.8 MiB** | **550 µs** |
| TypeScript | Kysely + pg | 285 µs | 180 µs | 119.5 MiB | 681 µs |
| TypeScript | Prisma + pg | 474 µs | 216 µs | 180.2 MiB | 949 µs |
| Go | sqlty + pgx | **210 µs** | **99 µs** | 17.1 MiB | **399 µs** |
| Go | sqlc + pgx | 210 µs | 101 µs | **16.9 MiB** | 398 µs |
| Go | GORM + pgx | 328 µs | 135 µs | 20.2 MiB | 546 µs |

App CPU includes the HTTP server and JSON. Postgres CPU is all server processes. Raw numbers:
[`results.json`](results.json). Runs of the same app differ by up to about 10%.

- **Python**: SQLAlchemy uses 3.1 times the CPU, SQLModel 3.4 times, and both 1.7 to 1.9 times
  the memory. Each ORM request is three round trips (`BEGIN`, the query, `COMMIT` or
  `ROLLBACK`) where psycopg in autocommit mode sends one, and SQLAlchemy sends its statements
  unprepared, while psycopg prepares a query after its fifth run.
- **TypeScript**: Kysely uses 1.3 times the CPU, Prisma 2.1 times and 1.6 times the memory.
  postgres.js prepares each query once; pg parses it on every request.
- **Go**: sqlty and sqlc both run a string through pgx, so they cost the same. GORM uses 1.6
  times the CPU and wraps each insert in a transaction.

## Run it

PostgreSQL with a `crud` database at `127.0.0.1:54331`, or set `DATABASE_URL`:

```bash
psql "$DATABASE_URL" -f examples/crud/schema.sql
cd examples/crud/python && uv sync && cd -
cd examples/crud/node && npm install && npx prisma generate && cd -
cd examples/crud/go && for app in sqlty sqlc gorm; do go build -o bin/$app ./$app; done && cd -
python3 examples/crud/bench.py            # or: bench.py python --runs 3
```

Each app also runs on its own: `python app_sqlty.py 8000`, `node app_sqlty.ts 8000`,
`go run ./sqlty 8000`.

Check the queries (the ESLint plugin comes from this repository until it is on npm, so run
`make wasm` and `cd npm && npm ci` first):

```bash
cd examples/crud/python && uv run sqlty check .
cd examples/crud/node && npx eslint .
cd examples/crud/go && go vet -vettool=$(which sqlty-vet) ./sqlty
```
