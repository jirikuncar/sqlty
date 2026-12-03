export const SLOT = "▢";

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

const PY = "from datetime import datetime\nfrom decimal import Decimal\n\nfrom sqlty import SQL\n\n";

const GO = 'package shop\n\nimport "github.com/jirikuncar/sqlty/go"\n\n';

export const LEVELS = [
  {
    language: "python",
    title: "First day: list the users",
    task: "Every user has a name. What type is `name`?",
    code: `${PY}users = SQL[tuple[int, ▢]]("--sql\\nSELECT id, name FROM users")\n`,
    answers: ["str"],
    lesson: "`name` is `text NOT NULL`, so every row holds a `str`. `SQL[T]` keeps the row type next to the query, where mypy, Pyright and ty can see it.",
  },
  {
    language: "python",
    title: "Marketing wants a mailing list",
    task: "Not every user has given an email. What type is `email`?",
    code: `${PY}contacts = SQL[tuple[str, ▢]]("--sql\\nSELECT name, email FROM users")\n`,
    answers: ["str | None"],
    lesson: "A column without `NOT NULL` can hold NULL, which psycopg returns as `None`. Call `email.lower()` on it and the code fails at run time; with `str | None`, the type checker catches it first.",
  },
  {
    language: "python",
    title: "Finance asks who spent what",
    task: "Some users have never ordered. What type is `total` in their rows?",
    code: `${PY}spend = SQL[tuple[str, ▢]]("""--sql
SELECT u.name, o.total
FROM users AS u
LEFT JOIN orders AS o ON o.user_id = u.id""")\n`,
    answers: ["Decimal | None"],
    lesson: "A user with no orders still gets a row, with NULL in every `orders` column. So on the outer side of a LEFT JOIN, even a `NOT NULL` column is nullable.",
  },
  {
    language: "python",
    title: "A new customer opens the dashboard",
    task: "A new customer has no orders yet. What does their SUM return?",
    code: `${PY}spent = SQL[tuple[▢]]("""--sql
SELECT SUM(total) FROM orders WHERE user_id = %(user_id)s""")\n`,
    answers: ["Decimal | None"],
    lesson: "SUM over zero rows is NULL, not 0, and so are MIN, MAX and AVG. A `numeric` arrives in Python as a `Decimal`.",
  },
  {
    language: "python",
    title: "Support counts a customer's orders",
    task: "A new customer has no orders yet. What does their COUNT return?",
    code: `${PY}placed = SQL[tuple[▢]]("""--sql
SELECT COUNT(*) FROM orders WHERE user_id = %(user_id)s""")\n`,
    answers: ["int"],
    lesson: "COUNT answers 0 for no rows, never NULL. sqlty reports `int | None` here as stale, so the `None` checks that follow can go.",
  },
  {
    language: "python",
    title: "Marketing prints the envelopes",
    task: "Each label joins a name and an email. What type is it?",
    code: `${PY}labels = SQL[tuple[▢]]("""--sql
SELECT name || ' <' || email || '>' FROM users""")\n`,
    answers: ["str | None"],
    lesson: "`||` returns NULL when either side is NULL, so one missing email blanks the whole label, name included. `concat()` skips NULL arguments and returns a `str`.",
  },
  {
    language: "python",
    title: "An analyst asks for an average",
    task: "`id` is a `bigint`. What type is its average?",
    code: `${PY}mean = SQL[tuple[▢]]("--sql\\nSELECT AVG(id) FROM orders")\n`,
    answers: ["Decimal | None"],
    lesson: "PostgreSQL returns the AVG of an integer column as `numeric`, so you get a `Decimal`, not an `int` or a `float`. Over no rows, it is NULL.",
  },
  {
    language: "python",
    title: "Growth asks for the latest signup",
    task: "`created_at` is `NOT NULL`. What type is the newest one?",
    code: `${PY}newest = SQL[tuple[▢]]("--sql\\nSELECT MAX(created_at) FROM users")
`,
    answers: ["datetime | None"],
    lesson: "MAX over no rows is NULL, even for a `NOT NULL` column. psycopg returns a `timestamptz` as a `datetime` with its time zone set.",
  },
  {
    language: "python",
    title: "Support searches by email",
    task: "The call passes `user_id` and `email`, in that order. Write the placeholder for `email`.",
    code: `from datetime import datetime
from decimal import Decimal

import psycopg

from sqlty import SQL

FIND = SQL[tuple[str]]("""--sql
SELECT name FROM users WHERE id = %s AND email = ▢""")


def find(conn: psycopg.Connection, user_id: int, email: str) -> None:
    conn.execute(FIND, (user_id, email))
`,
    answers: ["%s"],
    lesson: "psycopg reads only `%s` and `%(name)s`, and binds one value to each `%s`, in order. A `$2` or `?` stays plain text, so psycopg counts one placeholder, gets two values and raises before the query runs. sqlty reports it first.",
  },
  {
    language: "typescript",
    title: "The admin panel moves to TypeScript",
    task: "COUNT returns a `bigint`. What does postgres.js hand you for it?",
    code: `import postgres from "postgres";

const sql = postgres();

export const placed = () =>
  sql<{ n: ▢ }[]>\`SELECT COUNT(*) AS n FROM orders\`;
`,
    answers: ["string"],
    lesson: "postgres.js returns a `bigint` as a string by default: a JavaScript number cannot hold every 64-bit integer, and a `BigInt` does not survive `JSON.stringify`. Cast in SQL, `COUNT(*)::int`, to get a number.",
  },
  {
    language: "typescript",
    title: "The order page loads JSON",
    task: "`id` and `total` come back inside `json_build_object`. What types are they?",
    code: `import postgres from "postgres";

const sql = postgres();

export const cards = () =>
  sql<{ card: { id: ▢; total: ▢ } }[]>\`
    SELECT json_build_object('id', id, 'total', total) AS card FROM orders\`;
`,
    answers: ["number", "number"],
    lesson: "Inside JSON, PostgreSQL writes `bigint` and `numeric` as JSON numbers, and postgres.js parses JSON with `JSON.parse`. So both are a `number` here, unlike the strings of plain `bigint` and `numeric` columns, and a very large or precise value can lose digits.",
  },
  {
    language: "typescript",
    title: "Packing slips print the notes",
    task: "Each order is joined to its user. What type is `note`?",
    code: `import postgres from "postgres";

const sql = postgres();

export const notes = () =>
  sql<{ name: string; note: ▢ }[]>\`
    SELECT u.name, o.note FROM users AS u JOIN orders AS o ON o.user_id = u.id\`;
`,
    answers: ["string | null"],
    lesson: "An inner join keeps each column's nullability: `name` is still a string, and `note`, which has no `NOT NULL`, can be `null`.",
  },
  {
    language: "go",
    title: "The mailer is rewritten in Go",
    task: "Not every user has given an email. Which Go type fits the `Email` field?",
    code: `${GO}type Contact struct {
	Name  string
	Email ▢
}

var Contacts = sqlty.SQL[Contact, sqlty.NoParams](\`SELECT name, email FROM users\`)
`,
    answers: ["*string"],
    lesson: "pgx fails at run time when it scans NULL into a `string`. A `*string` is `nil` for NULL, so the scan succeeds and the code checks for `nil` instead.",
  },
  {
    language: "go",
    title: "The Go dashboard shows spend",
    task: "The dashboard sums a user's `numeric` totals. Which Go row type fits?",
    code: `${GO}var Spent = sqlty.SQL[▢, func(userID int64)](\`
	SELECT SUM(total) FROM orders WHERE user_id = $1\`)
`,
    answers: ["*float64"],
    lesson: "As in Python, SUM over no rows is NULL. Use a pointer, such as `*float64` or `*string`: it is `nil` when there is no sum.",
  },
  {
    language: "go",
    title: "Go looks a user up by id",
    task: "The query takes one parameter, `$1`, compared with `users.id`. Write its func type.",
    code: `${GO}type User struct {
	ID   int64
	Name string
}

var GetUser = sqlty.SQL[User, ▢](\`SELECT id, name FROM users WHERE id = $1\`)
`,
    answers: ["func(id int64)"],
    lesson: "`P` is a func type that names each parameter; like `R`, it exists only for the compiler and sqlty. `$1` is compared with `users.id`, a `bigint`, so `func(id string)` or `func(id int32)` is reported.",
  },
];
