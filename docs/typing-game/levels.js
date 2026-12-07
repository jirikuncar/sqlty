export const SLOT = "▢";

export const SCHEMA = `CREATE TYPE order_status AS ENUM
  ('pending', 'paid', 'shipped');

CREATE TABLE users (
  id bigint PRIMARY KEY,
  name text NOT NULL,
  email text,
  tags text[] NOT NULL DEFAULT '{}',
  created_at timestamptz NOT NULL
);

CREATE TABLE orders (
  id bigint PRIMARY KEY,
  user_id bigint NOT NULL
    REFERENCES users (id),
  status order_status NOT NULL,
  total numeric(10, 2) NOT NULL,
  note text
);

CREATE TABLE lines (
  id bigint PRIMARY KEY,
  order_id bigint NOT NULL
    REFERENCES orders (id),
  sku text NOT NULL,
  qty integer NOT NULL
);`;

export const STORIES = [
  { title: "Opening week", intro: "The shop goes live, and every team sends you a ticket." },
  { title: "The order API", intro: "The mobile app wants nested JSON, arrays and statuses from one query each." },
  { title: "The Go rewrite", intro: "The backend team ports the services to Go." },
];

const PY = "from decimal import Decimal\nfrom typing import Literal, TypedDict\n\nfrom sqlty import SQL\n\n";

const TS = 'import postgres from "postgres";\n\nconst sql = postgres();\n\n';

const GO = 'package shop\n\nimport "github.com/jirikuncar/sqlty/go"\n\n';

export const LEVELS = [
  {
    story: 0,
    language: "python",
    title: "First day: list the users",
    task: "Every user has a name. What type is `name`?",
    code: `${PY}users = SQL[tuple[int, ▢]]("--sql\\nSELECT id, name FROM users")\n`,
    answers: ["str"],
    lesson: "`name` is `text NOT NULL`, so every row holds a `str`. `SQL[T]` keeps the row type next to the query, where mypy, Pyright and ty can see it.",
  },
  {
    story: 0,
    language: "python",
    title: "Marketing wants a mailing list",
    task: "Not every user has given an email. What type is `email`?",
    code: `${PY}contacts = SQL[tuple[str, ▢]]("--sql\\nSELECT name, email FROM users")\n`,
    answers: ["str | None"],
    lesson: "A column without `NOT NULL` can hold NULL, which psycopg returns as `None`. Call `email.lower()` on it and the code fails at run time; with `str | None`, the type checker catches it first.",
  },
  {
    story: 0,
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
    story: 0,
    language: "python",
    title: "A new customer opens the dashboard",
    task: "A new customer has no orders yet. What does their SUM return?",
    code: `${PY}spent = SQL[tuple[▢]]("""--sql
SELECT SUM(total) FROM orders WHERE user_id = %(user_id)s""")\n`,
    answers: ["Decimal | None"],
    lesson: "SUM over zero rows is NULL, not 0, and so are MIN, MAX and AVG. A `numeric` arrives in Python as a `Decimal`.",
  },
  {
    story: 0,
    language: "python",
    title: "Support counts a customer's orders",
    task: "A new customer has no orders yet. What does their COUNT return?",
    code: `${PY}placed = SQL[tuple[▢]]("""--sql
SELECT COUNT(*) FROM orders WHERE user_id = %(user_id)s""")\n`,
    answers: ["int"],
    lesson: "COUNT answers 0 for no rows, never NULL. sqlty reports `int | None` here as stale, so the `None` checks that follow can go.",
  },
  {
    story: 0,
    language: "python",
    title: "Marketing prints the envelopes",
    task: "Each label joins a name and an email. What type is it?",
    code: `${PY}labels = SQL[tuple[▢]]("""--sql
SELECT name || ' <' || email || '>' FROM users""")\n`,
    answers: ["str | None"],
    lesson: "`||` returns NULL when either side is NULL, so one missing email blanks the whole label, name included. `concat()` skips NULL arguments and returns a `str`.",
  },
  {
    story: 0,
    language: "python",
    title: "Support searches by email",
    task: "The call passes `user_id` and `email`, in that order. Write the placeholder for `email`.",
    code: `from decimal import Decimal
from typing import Literal, TypedDict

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
    story: 1,
    language: "python",
    title: "The warehouse picks each order",
    task: "Each order gets the SKUs of its lines in one column. What type is that column?",
    code: `${PY}picks = SQL[tuple[int, ▢]]("""--sql
SELECT o.id, array_agg(l.sku)
FROM orders AS o
JOIN lines AS l ON l.order_id = o.id
GROUP BY o.id""")\n`,
    answers: ["list[str]"],
    lesson: "`array_agg` collects the group's values into a PostgreSQL array, which psycopg returns as a Python `list`. The inner join gives every group at least one line, so the array is never NULL.",
  },
  {
    story: 1,
    language: "python",
    title: "Profiles show a favourite tag",
    task: "`tags` is `NOT NULL`, but it can be empty. What type is its first element?",
    code: `${PY}favourite = SQL[tuple[▢]]("--sql\\nSELECT tags[1] FROM users")\n`,
    answers: ["str | None"],
    lesson: "Reading past the end of a PostgreSQL array returns NULL instead of raising, so `tags[1]` of an empty array is `None`. The array itself is `NOT NULL`; its elements are not.",
  },
  {
    story: 1,
    language: "python",
    title: "The app draws a status badge",
    task: "Two of the three statuses are already listed. Add the last one.",
    code: `${PY}badges = SQL[tuple[int, Literal['pending', 'paid', ▢]]]("""--sql
SELECT id, status FROM orders""")\n`,
    answers: ["'shipped'"],
    wrong: ["'cancelled'"],
    lesson: "An enum column holds only its labels, so sqlty types it as their `Literal`. A label that the enum lacks, or one that is missing from the `Literal`, is reported as `literal-mismatch`.",
  },
  {
    story: 1,
    language: "python",
    title: "The stock screen counts SKUs",
    task: "One JSON object maps each SKU to its quantity. What type is it, on a day with no lines yet?",
    code: `${PY}class Stock(TypedDict):
    stock: ▢


levels = SQL[Stock]("--sql\\nSELECT jsonb_object_agg(sku, qty) AS stock FROM lines")\n`,
    answers: ["dict[str, int] | None"],
    lesson: "`jsonb_object_agg` builds a JSON object with one key per SKU, so it is a `dict[str, int]`. Like every aggregate but COUNT, it is NULL over no rows.",
  },
  {
    story: 1,
    language: "python",
    title: "The order API returns its lines",
    task: "Each order is a JSON document with its lines, and a new order has none yet. What types are `sku` and `qty`?",
    code: `${PY}class Line(TypedDict):
    sku: ▢
    qty: ▢


class Order(TypedDict):
    id: int
    lines: list[Line]


orders = SQL[Order]("""--sql
SELECT o.id, json_agg(json_build_object('sku', l.sku, 'qty', l.qty)) AS lines
FROM orders AS o
LEFT JOIN lines AS l ON l.order_id = o.id
GROUP BY o.id""")\n`,
    answers: ["str | None", "int | None"],
    lesson: "An order with no lines gets one row from the LEFT JOIN, with NULL in every `lines` column, and `json_agg` turns it into `[{\"sku\": null, \"qty\": null}]`. Add `FILTER (WHERE l.id IS NOT NULL)` and `coalesce(..., '[]')` to get an empty list and non-null members.",
  },
  {
    story: 1,
    language: "typescript",
    title: "The order page loads JSON",
    task: "`id` and `total` come back inside `json_build_object`. What types are they?",
    code: `${TS}export const cards = () =>
  sql<{ card: { id: ▢; total: ▢ } }[]>\`
    SELECT json_build_object('id', id, 'total', total) AS card FROM orders\`;
`,
    answers: ["number", "number"],
    lesson: "Inside JSON, PostgreSQL writes `bigint` and `numeric` as JSON numbers, and postgres.js parses JSON with `JSON.parse`. So both are a `number` here, unlike the strings of plain `bigint` and `numeric` columns, and a very large or precise value can lose digits.",
  },
  {
    story: 1,
    language: "typescript",
    title: "The profile says how long you have been a member",
    task: "Subtracting two timestamps gives an `interval`. What does postgres.js hand you for it?",
    code: `${TS}export const ages = () =>
  sql<{ age: ▢ }[]>\`SELECT now() - created_at AS age FROM users\`;
`,
    answers: ["string"],
    lesson: "postgres.js parses numbers, booleans, dates and JSON, and leaves every other type as the text PostgreSQL sends, such as `1 day 02:03:04`. Python's psycopg reads the same column as a `timedelta`.",
  },
  {
    story: 2,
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
    story: 2,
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
    story: 2,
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
  {
    story: 2,
    language: "go",
    title: "Marketing finds users by tag",
    task: "`$1` is compared with the elements of `tags`. Which Go type does the parameter take?",
    code: `${GO}type Tagged struct {
	ID   int64
	Name string
}

var ByTag = sqlty.SQL[Tagged, func(tag ▢)](\`
	SELECT id, name FROM users WHERE $1 = ANY(tags)\`)
`,
    answers: ["string"],
    lesson: "`= ANY(array)` compares a value with each element, so `$1` takes the element type, `text`, not the array. A `[]string` belongs to a parameter compared with the whole array, such as `tags && $1`.",
  },
  {
    story: 2,
    language: "go",
    title: "Support ranks the busiest customers",
    task: "COUNT returns a `bigint`. Which Go integer fits the `Orders` field?",
    code: `${GO}type Busy struct {
	UserID int64
	Orders ▢
}

var Busiest = sqlty.SQL[Busy, sqlty.NoParams](\`
	SELECT user_id, COUNT(*) AS orders FROM orders GROUP BY user_id\`)
`,
    answers: ["int64"],
    wrong: ["int32"],
    lesson: "A `bigint` needs 64 bits, so pgx refuses to scan it into an `int32`, even when the count is small. `int64` or `int` fits, and COUNT is never NULL, so no pointer.",
  },
  {
    story: 2,
    language: "go",
    title: "The packing station lists SKUs",
    task: "Each order gets the SKUs of its lines in one column. Which Go type fits the `SKUs` field?",
    code: `${GO}type Packing struct {
	OrderID int64
	SKUs    ▢
}

var ToPack = sqlty.SQL[Packing, sqlty.NoParams](\`
	SELECT o.id AS order_id, array_agg(l.sku) AS skus
	FROM orders AS o JOIN lines AS l ON l.order_id = o.id
	GROUP BY o.id\`)
`,
    answers: ["[]string"],
    lesson: "pgx scans a PostgreSQL array into a Go slice of its element type, so a `text[]` becomes `[]string`. The inner join gives every order at least one line.",
  },
];
