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
    task: "What type is `email`?",
    code: `${PY}contacts = SQL[tuple[str, ▢]]("--sql\\nSELECT name, email FROM users")\n`,
    answers: ["str | None"],
    lesson: "A column without `NOT NULL` can hold NULL, which psycopg returns as `None`. Call `email.lower()` on it and the code fails at run time; with `str | None`, the type checker catches it first.",
  },
  {
    story: 0,
    language: "python",
    title: "Finance asks who spent what",
    task: "What type is `total` in each row?",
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
    task: "`total` is `numeric`. What does SUM give back?",
    code: `${PY}spent = SQL[tuple[▢]]("""--sql
SELECT SUM(total) FROM orders WHERE user_id = %(user_id)s""")\n`,
    answers: ["Decimal | None"],
    lesson: "SUM over zero rows is NULL, not 0, and so are MIN, MAX and AVG. A `numeric` arrives in Python as a `Decimal`.",
  },
  {
    story: 0,
    language: "python",
    title: "Support counts a customer's orders",
    task: "What does COUNT give back?",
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
    task: "The call passes a dict. Write the placeholder for `email`.",
    code: `from decimal import Decimal
from typing import Literal, TypedDict

import psycopg

from sqlty import SQL

FIND = SQL[tuple[str]]("""--sql
SELECT name FROM users WHERE id = %(user_id)s AND email = ▢""")


def find(conn: psycopg.Connection, user_id: int, email: str) -> None:
    conn.execute(FIND, {"user_id": user_id, "email": email})
`,
    answers: ["%(email)s"],
    wrong: ["%s"],
    lesson: "psycopg binds `%s` by position and `%(name)s` by key, and `%b` or `%t` ask for binary or text format. One query uses one style: mixing `%s` with `%(user_id)s` raises before the query runs, and a `$2` or `?` stays plain text. sqlty reports both first.",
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
    task: "What type is the first element of `tags`?",
    code: `${PY}favourite = SQL[tuple[▢]]("--sql\\nSELECT tags[1] FROM users")\n`,
    answers: ["str | None"],
    lesson: "Reading past the end of a PostgreSQL array returns NULL instead of raising, so `tags[1]` of an empty array is `None`. The array itself is `NOT NULL`; its elements are not.",
  },
  {
    story: 1,
    language: "python",
    title: "Growth charts sign-ups by year",
    task: "What type is the year?",
    code: `${PY}years = SQL[tuple[int, ▢]]("""--sql
SELECT id, EXTRACT(year FROM created_at) FROM users""")\n`,
    answers: ["Decimal"],
    wrong: ["int"],
    lesson: "Since PostgreSQL 14, `EXTRACT` returns `numeric`, so even a whole year arrives as `Decimal('2026')`. Before 14 it was `double precision`. Cast with `::int` when an `int` is wanted.",
  },
  {
    story: 1,
    language: "python",
    title: "The stock screen counts SKUs",
    task: "One JSON object maps each SKU to its quantity. What type is it?",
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
    task: "Each order is a JSON document with its lines. What types are `sku` and `qty`?",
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
    title: "Receipts show the order number",
    task: "What does postgres.js hand you for `id` and `total`?",
    code: `${TS}export const receipts = () =>
  sql<{ id: ▢; total: ▢ }[]>\`SELECT id, total FROM orders\`;
`,
    answers: ["string", "string"],
    lesson: "A JavaScript `number` holds integers exactly only up to 2^53 and has no decimal type, so postgres.js returns `bigint` and `numeric` as strings by default. Parse them with `BigInt` or a decimal library, or set the `types` option.",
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
    task: "What does postgres.js hand you for `age`?",
    code: `${TS}export const ages = () =>
  sql<{ age: ▢ }[]>\`SELECT now() - created_at AS age FROM users\`;
`,
    answers: ["string"],
    lesson: "Subtracting two timestamps gives an `interval`. postgres.js parses small integers, floats, booleans, dates and JSON, and leaves every other type as the text PostgreSQL sends, such as `1 day 02:03:04`. Python's psycopg reads the same column as a `timedelta`.",
  },
  {
    story: 2,
    language: "go",
    title: "The mailer shows each user's latest order",
    task: "Which Go type fits `Status`?",
    code: `${GO}type Latest struct {
	Name   string
	Status ▢
}

var LatestStatus = sqlty.SQL[Latest, sqlty.NoParams](\`
	SELECT u.name,
		(SELECT o.status FROM orders AS o WHERE o.user_id = u.id ORDER BY o.id DESC LIMIT 1) AS status
	FROM users AS u\`)
`,
    answers: ["*string"],
    lesson: "A scalar subquery that finds no row returns NULL, even when the column it reads is `NOT NULL`. pgx fails at run time when it scans NULL into a `string`; a `*string` is `nil` instead.",
  },
  {
    story: 2,
    language: "go",
    title: "Packing totals the units of an order",
    task: "`qty` is an `integer`. Which Go row type fits?",
    code: `${GO}var Units = sqlty.SQL[▢, func(orderID int64)](\`
	SELECT SUM(qty) FROM lines WHERE order_id = $1\`)
`,
    answers: ["*int64"],
    lesson: "SUM of an `integer` is a `bigint`, so it cannot overflow, and like every aggregate but COUNT it is NULL over no rows. So the row is a `*int64`, not an `int32`.",
  },
  {
    story: 2,
    language: "go",
    title: "The admin page lists the newest users",
    task: "Write the Go type of `n`.",
    code: `${GO}type Recent struct {
	ID   int64
	Name string
}

var Newest = sqlty.SQL[Recent, func(n ▢)](\`
	SELECT id, name FROM users ORDER BY created_at DESC LIMIT $1\`)
`,
    answers: ["int64"],
    wrong: ["int32"],
    lesson: "`LIMIT` takes a `bigint`, so `$1` is one too. `P` names each parameter with the Go type of its PostgreSQL type, `int64` or `int` here, and sqlty reports a type that differs, such as `int32` or `string`.",
  },
  {
    story: 2,
    language: "go",
    title: "Marketing finds users by tag",
    task: "Which Go type does `tag` take?",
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
    title: "The app marks VIP customers",
    task: "Which Go type fits the `VIP` field?",
    code: `${GO}type Flag struct {
	ID  int64
	VIP ▢
}

var Flags = sqlty.SQL[Flag, sqlty.NoParams](\`SELECT id, 'vip' = ANY(tags) AS vip FROM users\`)
`,
    answers: ["*bool"],
    wrong: ["bool"],
    lesson: "`tags` is `NOT NULL`, but its elements are not. When no element matches and one of them is NULL, `= ANY` returns NULL instead of false, so the field is a `*bool`. `coalesce(..., false)` makes it a `bool`.",
  },
];
