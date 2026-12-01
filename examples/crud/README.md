# CRUD without an ORM

One `GET /users/{id}` and one `POST /users` per app, each endpoint one typed SQL query sent
through the driver, next to the ORMs most projects in that language reach for.
Every app in a language shares the HTTP layer from the standard library, so the data layer is
the only difference. Languages are not compared with each other.

| Language | sqlty way | Compared with |
|----------|-----------|---------------|
| Python | [`SQL[R, P]`](python/app_sqlty.py) with psycopg 3.3 | [SQLAlchemy 2.1 ORM](python/app_sqlalchemy.py), [SQLModel 0.0.50](python/app_sqlmodel.py) |
| TypeScript | [`sql<Row[]>`](node/app_sqlty.ts) with postgres.js 3.4, row types from the [ESLint plugin](../../docs/recipes/eslint.md) | [Prisma 7.10](node/app_prisma.ts), [TypeORM 1.1](node/app_typeorm.ts), [Drizzle 0.45](node/app_drizzle.ts) (all on pg 8) |
| Go | [`sqlty.SQL[R, P]`](go/sqlty/main.go) with pgx 5 and `pgxq` | [GORM 1.31](go/gorm/main.go), [ent 0.14](go/ent/main.go) (both on pgx 5) |

`sqlty check`, `eslint` and `go vet -vettool=sqlty-vet` check each query and its row type
against [`schema.sql`](schema.sql) without a database.

## Results

Median of 5 runs, each 10,000 requests (half `POST`, half `GET` of a random seeded row) after
2,000 warm-up requests, one client sending one request at a time over a kept-alive connection.
PostgreSQL 16 on the same 4-core Intel Xeon 2.1 GHz cloud VM; Python 3.14, Node.js 22.23 (runs
`.ts` files directly), Go 1.25.

| Language | App | App CPU per request | Postgres CPU per request | RSS after the run | p50 latency |
|----------|-----|--------------------:|-------------------------:|------------------:|------------:|
| Python | sqlty + psycopg | **239 µs** | **83 µs** | **37.7 MiB** | **524 µs** |
| Python | SQLAlchemy | 785 µs | 227 µs | 62.8 MiB | 1,307 µs |
| Python | SQLModel | 870 µs | 249 µs | 72.5 MiB | 1,455 µs |
| TypeScript | sqlty + postgres.js | **157 µs** | **68 µs** | **115.6 MiB** | **348 µs** |
| TypeScript | Prisma | 350 µs | 159 µs | 179.9 MiB | 665 µs |
| TypeScript | TypeORM | 375 µs | 180 µs | 131.9 MiB | 685 µs |
| TypeScript | Drizzle | 318 µs | 168 µs | 133.5 MiB | 685 µs |
| Go | sqlty + pgx | **195 µs** | 86 µs | **17.0 MiB** | **361 µs** |
| Go | GORM | 305 µs | 117 µs | 20.0 MiB | 469 µs |
| Go | ent | 214 µs | **79 µs** | 22.8 MiB | 368 µs |

App CPU includes the HTTP server and JSON. Postgres CPU is all server processes. Raw numbers:
[`results.json`](results.json). Runs of the same app differ by up to about 10%.

- **Python**: SQLAlchemy uses 3.3 times the CPU, SQLModel 3.6 times, and both 1.7 to 1.9 times
  the memory. Each ORM request is three round trips (`BEGIN`, the query, `COMMIT` or
  `ROLLBACK`) where psycopg in autocommit mode sends one, and SQLAlchemy sends its statements
  unprepared, while psycopg prepares a query after its fifth run.
- **TypeScript**: the ORMs use 2.0 (Drizzle) to 2.4 (TypeORM) times the CPU, and Prisma 1.6
  times the memory. postgres.js prepares each query once; pg parses it on every request.
  TypeORM also wraps each insert in a transaction.
- **Go**: GORM uses 1.6 times the CPU and wraps each insert in a transaction. ent sends one
  prepared statement per request, as pgx does for sqlty, and is within the noise on CPU; it
  generates about 3,700 lines of Go for one table and uses 1.3 times the memory.

## Run it

PostgreSQL with a `crud` database at `127.0.0.1:54331`, or set `DATABASE_URL`:

```bash
psql "$DATABASE_URL" -f examples/crud/schema.sql
cd examples/crud/python && uv sync && cd -
cd examples/crud/node && npm install && npx prisma generate && cd -
cd examples/crud/go && for app in sqlty gorm ent; do go build -o bin/$app ./$app; done && cd -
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
