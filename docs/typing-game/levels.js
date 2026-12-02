export const SCHEMA = `CREATE TABLE users (
  id bigint PRIMARY KEY,
  name text NOT NULL,
  email text,
  created_at timestamptz NOT NULL
);

CREATE TABLE orders (
  id bigint PRIMARY KEY,
  user_id bigint NOT NULL
    REFERENCES users (id),
  total numeric(10, 2) NOT NULL,
  note text
);`;

const PY = "from decimal import Decimal\n\nfrom sqlty import SQL\n\n";

const GO = 'package shop\n\nimport "github.com/jirikuncar/sqlty/go"\n\n';

export const LEVELS = [
  {
    language: "python",
    title: "Warm-up",
    task: "Type the Python type of the `name` column.",
    code: `${PY}users = SQL[tuple[int, ▢]]("--sql\\nSELECT id, name FROM users")\n`,
    answers: ["str"],
    lesson: "`name` is `text NOT NULL`, so every row holds a `str`. `SQL[T]` records the row type next to the query, where a type checker can see it.",
  },
  {
    language: "python",
    title: "Nobody said NOT NULL",
    task: "`email` has no constraint. What does a row hold?",
    code: `${PY}contacts = SQL[tuple[str, ▢]]("--sql\\nSELECT name, email FROM users")\n`,
    answers: ["str | None"],
    lesson: "A column without `NOT NULL` can hold NULL, which arrives in Python as `None`. Forget it, and `email.lower()` fails in production, not in review.",
  },
  {
    language: "python",
    title: "The LEFT JOIN trap",
    task: "`orders.total` is `NOT NULL`. Is it still, after this join?",
    code: `${PY}spend = SQL[tuple[str, ▢]]("""--sql
SELECT u.name, o.total
FROM users AS u
LEFT JOIN orders AS o ON o.user_id = u.id""")\n`,
    answers: ["Decimal | None"],
    lesson: "A user with no orders still gets a row, with NULL in every `orders` column. The outer side of a LEFT JOIN makes even `NOT NULL` columns nullable.",
  },
  {
    language: "python",
    title: "The sum of nothing",
    task: "What does SUM return for a user with no orders?",
    code: `${PY}spent = SQL[tuple[▢]]("""--sql
SELECT SUM(total) FROM orders WHERE user_id = %(user_id)s""")\n`,
    answers: ["Decimal | None"],
    lesson: "SUM over zero rows is NULL, not 0. So are MIN, MAX and AVG. The type of `numeric` in Python is `Decimal`.",
  },
  {
    language: "python",
    title: "COUNT never lies",
    task: "And COUNT over zero rows?",
    code: `${PY}placed = SQL[tuple[▢]]("""--sql
SELECT COUNT(*) FROM orders WHERE user_id = %(user_id)s""")\n`,
    answers: ["int"],
    lesson: "COUNT is the one aggregate that answers 0 for no rows. Writing `int | None` is not safe, it is stale: sqlty reports it, so the `None` checks downstream can go.",
  },
  {
    language: "python",
    title: "COALESCE to the rescue",
    task: "The NULL from SUM is gone. What is left?",
    code: `${PY}spent = SQL[tuple[▢]]("""--sql
SELECT COALESCE(SUM(total), 0) FROM orders WHERE user_id = %(user_id)s""")\n`,
    answers: ["Decimal"],
    lesson: "COALESCE takes the first argument that is not NULL, and the literal `0` never is. The type stays `Decimal`: the `0` is cast to numeric.",
  },
  {
    language: "python",
    title: "Average of integers",
    task: "`id` is a `bigint`. What is its average?",
    code: `${PY}mean = SQL[tuple[▢]]("--sql\\nSELECT AVG(id) FROM orders")\n`,
    answers: ["Decimal | None"],
    lesson: "PostgreSQL averages integers as `numeric`, so the answer is a `Decimal`, not an `int`. And AVG of an empty table is NULL.",
  },
  {
    language: "python",
    title: "The latest signup",
    task: "`created_at` is `NOT NULL`. Is the newest one?",
    code: `from datetime import datetime

from sqlty import SQL

newest = SQL[tuple[▢]]("--sql\\nSELECT MAX(created_at) FROM users")
`,
    answers: ["datetime | None"],
    lesson: "MAX over an empty table is NULL, whatever the column says. A `timestamptz` arrives as a `datetime` that knows its time zone.",
  },
  {
    language: "typescript",
    title: "COUNT is a string",
    task: "postgres.js reads a `bigint` count. What type does it hand you?",
    code: `import postgres from "postgres";

const sql = postgres();

export const placed = () =>
  sql<{ n: ▢ }[]>\`SELECT COUNT(*) AS n FROM orders\`;
`,
    answers: ["string"],
    lesson: "COUNT returns `bigint`, which can exceed `Number.MAX_SAFE_INTEGER`, so the driver returns it as a string. Cast in SQL (`COUNT(*)::int`) to get a number.",
  },
  {
    language: "typescript",
    title: "Money is text",
    task: "And a `numeric(10, 2)`?",
    code: `import postgres from "postgres";

const sql = postgres();

export const totals = () =>
  sql<{ id: string; total: ▢ }[]>\`SELECT id, total FROM orders\`;
`,
    answers: ["string"],
    lesson: "JavaScript numbers are floats, and floats lose cents. Drivers return `numeric` as a string so no digit is lost.",
  },
  {
    language: "typescript",
    title: "Optional notes",
    task: "An inner join this time. Can `note` be missing?",
    code: `import postgres from "postgres";

const sql = postgres();

export const notes = () =>
  sql<{ name: string; note: ▢ }[]>\`
    SELECT u.name, o.note FROM users AS u JOIN orders AS o ON o.user_id = u.id\`;
`,
    answers: ["string | null"],
    lesson: "An inner join keeps nullability as it is: `name` stays a string, but `note` has no `NOT NULL`, so it comes back as `null` sometimes.",
  },
  {
    language: "go",
    title: "Pointers for NULL",
    task: "Which Go type can hold a NULL `email`?",
    code: `${GO}type Contact struct {
	Name  string
	Email ▢
}

var Contacts = sqlty.SQL[Contact, sqlty.NoParams](\`SELECT name, email FROM users\`)
`,
    answers: ["*string"],
    lesson: "Scanning NULL into a plain `string` is an error at run time. A pointer is `nil` for NULL, so the scan works and the compiler makes you check it.",
  },
  {
    language: "go",
    title: "SUM in Go",
    task: "Pick a row type for a SUM of `numeric`.",
    code: `${GO}var Spent = sqlty.SQL[▢, func(userID int64)](\`
	SELECT SUM(total) FROM orders WHERE user_id = $1\`)
`,
    answers: ["*float64"],
    lesson: "The same trap as in Python: SUM of no rows is NULL. Any type that can hold a numeric works, as long as it is a pointer.",
  },
  {
    language: "go",
    title: "Typed parameters",
    task: "Give the query its parameter as a func type.",
    code: `${GO}type User struct {
	ID   int64
	Name string
}

var GetUser = sqlty.SQL[User, ▢](\`SELECT id, name FROM users WHERE id = $1\`)
`,
    answers: ["func(id int64)"],
    lesson: "`P` lists the parameters as a func type, so their names show up in your editor. `$1` is compared with `users.id`, a `bigint`, so `func(id string)` is reported.",
  },
];
