import { describe, it } from "node:test";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { RuleTester } from "eslint";
import parser from "@typescript-eslint/parser";
import plugin from "../index.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const schema = fileURLToPath(new URL("./fixtures/schema.sql", import.meta.url));
const empty = fileURLToPath(new URL("./fixtures/empty.sql", import.meta.url));
const plain = fileURLToPath(new URL("./fixtures/plain.sql", import.meta.url));
const arms = fileURLToPath(new URL("./fixtures/arms.sql", import.meta.url));
const keys = fileURLToPath(new URL("./fixtures/keys.sql", import.meta.url));
const mapped = [{ schema: keys, overrides: { types: { "orders.customer_id": "CustomerId" } } }];
const tester = new RuleTester({ languageOptions: { parser } });
const rule = plugin.rules["check-sql"];
const options = (more = {}) => [{ schema, ...more }];
const user = "{ id: string; name: string; email: string | null }";

tester.run("check-sql", rule, {
  valid: [
    { options: mapped, code: "sql<{ id: CustomerId }>`SELECT id FROM customers`" },
    { options: options(), code: `sql<${user}>\`SELECT id, name, email FROM users\`` },
    { options: options(), code: "sql<{ n: number }>`SELECT 1 AS n`" },
    { options: [{ schema: arms }], code: "sql<{ kind: 'card'; card: string; iban: null } | { kind: 'iban'; card: null; iban: string }>`SELECT kind, card, iban FROM payments`" },
    { options: options(), code: "sql`DELETE FROM users WHERE id = ${id}`" },
    { options: options(), code: "sql<{ id: string }>`DELETE FROM users WHERE id = ${id} RETURNING id`" },
    { options: options({ rules: { "row-type-without-rows": "ignore" } }), code: "sql<{ id: string }[]>`DELETE FROM users WHERE id = ${id}`" },
    { options: options(), code: "other`SELECT nope FROM nowhere`" },
    { options: options(), code: "sql`SELECT * FROM ${sql(table)}`" },
    {
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: "sql`SELECT id FROM users`",
    },
    {
      options: options({ dialect: "mysql", targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: "sql`SELECT id FROM users WHERE id = ${id}`",
    },
    { options: [{ schema: empty }], code: "sql<{ n: number }>`SELECT 1 AS n`" },
    {
      name: "columns that share a key get no row type",
      options: options({ rules: { "duplicate-column": "ignore" } }),
      code: "sql`SELECT u.id, v.id FROM users u JOIN users v ON v.id = u.id`",
    },
    {
      name: "a type alias or an interface of the file with the row's shape",
      options: options({ targets: [{ tag: "sql", transform: "{type}[]" }] }),
      code: `type Id = string;
        type User = { id: Id; name: string; email: string | null };
        interface Named {
          /** a person's name */
          name: string // never empty
        }
        sql<User[]>\`SELECT id, name, email FROM users\`;
        sql<Named[]>\`SELECT name FROM users\`;`,
    },
    {
      name: "an imported row type is not judged",
      options: options(),
      code: 'import type { User } from "./types"; sql<User>`SELECT id, name, email FROM users`',
    },
    {
      name: "a qualified, merged or class row type is not judged",
      options: options(),
      code: `import type * as T from "./types";
        interface Merged { id: number } interface Merged { name: string }
        class Row { id = 0 }
        sql<T.User>\`SELECT id FROM users\`; sql<Merged>\`SELECT id FROM users\`; sql<Row>\`SELECT id FROM users\`;`,
    },
    {
      name: "an interface that extends another is not judged",
      options: options(),
      code: "interface Base { id: number } interface User extends Base {} sql<User>`SELECT id FROM users`",
    },
    {
      name: "an enum union written with double quotes",
      options: options(),
      code: 'sql<{ kind: "dog" | "cat" | "hamster" }>`SELECT kind FROM pets`',
    },
    {
      options: options({ targets: [{ tag: "/db\\.(one|many)/" }] }),
      code: "db.one<{ id: string }>`SELECT id FROM users WHERE name = ${name}`",
    },
    {
      name: "fragments compose with the query they are spliced into, directly, through a const, an arrow or ?:",
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: `const cond = sql\`WHERE id > \${1}\`;
const olderThan = (x) => sql\`AND id > \${x}\`;
export const direct = () => sql\`SELECT id FROM users \${sql\`WHERE id > \${1}\`}\`;
export const viaConst = () => sql\`SELECT id FROM users \${cond}\`;
export const ternary = (id) => sql\`SELECT id FROM users \${id ? sql\`WHERE id = \${id}\` : sql\`\`}\`;
export const partial = (filter) => sql\`SELECT * FROM users WHERE name IS NOT NULL \${filter ? olderThan(50) : sql\`\`}\`;`,
    },
    {
      name: "a const holding a ?: of fragments, branches with one test taken together, and a recursive arrow",
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: `export const local = (id) => { const filter = id ? sql\`WHERE id > \${id}\` : sql\`\`; return sql\`SELECT id FROM users \${filter}\`; };
export const same = (id) => sql\`SELECT id FROM users \${id ? sql\`WHERE id > \${id}\` : sql\`\`} \${id ? sql\`AND id > 0\` : sql\`\`}\`;
const build = (n) => (n > 0 ? build(n - 1) : sql\`SELECT 1\`);`,
    },
    {
      name: "without type information a list helper skips the query and a value after IN is not judged",
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: "sql`SELECT nope FROM users WHERE id IN ${sql(ids)}`; sql`SELECT id FROM users WHERE id IN ${ids}`",
    },
    {
      name: "a fragment whose SQL is not known skips the query",
      options: options(),
      code: "declare const where: any; sql`SELECT * FROM ${sql(table)} ${sql`WHERE nope = 1`}`; sql`SELECT nope FROM users ${a ? sql(b) : sql``}`",
    },
  ],
  invalid: [
    {
      name: "a table split by CHECK arms gets a union row type",
      options: [{ schema: arms }],
      code: "sql<{ kind: 'card' | 'iban'; card: string; iban: string }>`SELECT kind, card, iban FROM payments`",
      output: "sql<{ kind: 'card'; card: string; iban: null } | { kind: 'iban'; card: null; iban: string }>`SELECT kind, card, iban FROM payments`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "a JavaScript file gets SQL problems, not row types",
      filename: "queries.js",
      options: options(),
      code: "sql`SELECT nme FROM users`; sql`SELECT id FROM users`",
      errors: [{ messageId: "sql", suggestions: 1 }],
    },
    {
      name: "a missing row type is added after the tag",
      options: options(),
      code: "const rows = await sql`SELECT id, name, email FROM users WHERE id = ${id}`",
      output: `const rows = await sql<${user}>\`SELECT id, name, email FROM users WHERE id = \${id}\``,
      errors: [{ messageId: "sql" }],
    },
    {
      name: "a wrong row type is replaced",
      options: options(),
      code: "sql<{ id: number }>`SELECT id FROM users`",
      output: "sql<{ id: string }>`SELECT id FROM users`",
      errors: [{ messageId: "sql", line: 1, column: 4 }],
    },
    {
      name: "a type alias with another shape is reported",
      options: options({ targets: [{ tag: "sql", transform: "{type}[]" }] }),
      code: "type User = { id: number }; sql<User[]>`SELECT id FROM users`",
      output: "type User = { id: number }; sql<{ id: string }[]>`SELECT id FROM users`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "a parameter does not hide the type of its name, nor an alias itself",
      options: options(),
      code: "type User = { id: number }; type Loop = Loop[]; (User) => sql<User>`SELECT id FROM users`; sql<Loop>`SELECT id FROM users`",
      output: "type User = { id: number }; type Loop = Loop[]; (User) => sql<{ id: string }>`SELECT id FROM users`; sql<{ id: string }>`SELECT id FROM users`",
      errors: [{ messageId: "sql" }, { messageId: "sql" }],
    },
    {
      name: "a union alias in an array keeps its grouping",
      options: options({ targets: [{ tag: "sql", transform: "{type}[]" }] }),
      code: "type Row = { id: string } | { id: null }; sql<Row[]>`SELECT id FROM users`",
      output: "type Row = { id: string } | { id: null }; sql<{ id: string }[]>`SELECT id FROM users`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "an unknown column is reported where it is written, with a suggestion",
      options: options(),
      code: "sql`SELECT nme FROM users WHERE id = ${id}`",
      errors: [
        {
          message: "column `nme` does not exist in `users`; did you mean `name`? [unknown-column]",
          column: 12,
          endColumn: 15,
          suggestions: [{ messageId: "fix", output: "sql`SELECT name FROM users WHERE id = ${id}`" }],
        },
      ],
    },
    {
      name: "offsets after an interpolation stay in place",
      options: options(),
      code: "sql`SELECT id FROM users WHERE name = ${longExpression.name} AND emial = ''`",
      errors: [
        {
          messageId: "sql",
          column: 66,
          endColumn: 71,
          suggestions: [{ messageId: "fix", output: "sql`SELECT id FROM users WHERE name = ${longExpression.name} AND email = ''`" }],
        },
      ],
    },
    {
      name: "lines and escapes before the mistake",
      options: options(),
      code: String.raw`sql${"`"}
  SELECT '\u{1F600}\\\`' AS x
  FROM users
  WHERE emial = ${"${email}"}${"`"}`,
      errors: [{ messageId: "sql", line: 4, column: 9, endLine: 4, endColumn: 14, suggestions: 1 }],
    },
    {
      name: "an unknown table",
      options: options(),
      code: "sql`SELECT id FROM people`",
      errors: [{ messageId: "sql", column: 20, endColumn: 26 }],
    },
    {
      name: "a query that does not parse",
      options: options(),
      code: "sql`SELEC id FROM users`",
      errors: [{ messageId: "sql", column: 5, endColumn: 24 }],
    },
    {
      name: "node-postgres and postgres.js differ on numeric arrays",
      options: options({ driver: "pg" }),
      code: "sql`SELECT balance, scores, tags, created_at FROM users`",
      output: "sql<{ balance: string; scores: number[] | null; tags: string[]; created_at: Date }>`SELECT balance, scores, tags, created_at FROM users`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "enum and CHECK columns are unions of their values, an enum array too in postgres.js",
      options: options(),
      code: "sql`SELECT kind, likes, size FROM pets`",
      output: "sql<{ kind: 'dog' | 'cat' | 'hamster'; likes: ('dog' | 'cat' | 'hamster')[] | null; size: 'small' | 'large' | null }>`SELECT kind, likes, size FROM pets`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "JSON built from an enum or CHECK column keeps its values",
      options: options(),
      code: "sql`SELECT json_build_object('kind', kind, 'size', size) AS pet FROM pets`",
      output: "sql<{ pet: { kind: 'dog' | 'cat' | 'hamster'; size: 'small' | 'large' | null } }>`SELECT json_build_object('kind', kind, 'size', size) AS pet FROM pets`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "node-postgres leaves an enum array as its text, and overrides replace a union",
      options: options({ driver: "pg", overrides: { types: { PET: "Pet" } } }),
      code: "sql<{ kind: string; likes: string | null }>`SELECT kind, likes FROM pets`",
      output: "sql<{ kind: Pet; likes: Pet[] | null }>`SELECT kind, likes FROM pets`",
      errors: [
        { message: "column `kind` is Pet, but `kind` in the row type is string [column-type-mismatch]" },
        { message: "column `likes` is Pet[] | null, but `likes` in the row type is string | null [column-type-mismatch]" },
      ],
    },
    {
      name: "the query fragments compose is checked once per branch, its problems once",
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: `const cond = sql\`WHERE age > \${1}\`;
export const viaConst = () => sql\`SELECT id FROM persn \${cond}\`;
export const ternary = (age) => sql\`SELECT id FROM users \${age ? sql\`WHERE nope > \${age}\` : sql\`\`}\`;`,
      errors: [
        { message: "table `persn` is not defined in the schema [unknown-table]", line: 2 },
        { message: "column `nope` does not exist in `users` [unknown-column]", line: 3 },
      ],
    },
    {
      name: "branches that agree on the row type get it, branches that do not get none",
      options: options(),
      code: "export const a = (id) => sql`SELECT id FROM users ${id ? sql`WHERE id = ${id}` : sql``}`; export const b = (n) => sql`SELECT ${n ? sql`id` : sql`name`} FROM users`;",
      output: "export const a = (id) => sql<{ id: string }>`SELECT id FROM users ${id ? sql`WHERE id = ${id}` : sql``}`; export const b = (n) => sql`SELECT ${n ? sql`id` : sql`name`} FROM users`;",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "JSON built in the query is its shape, dates as strings",
      options: options(),
      code: "sql`SELECT json_build_object('id', id, 'email', email, 'at', created_at) AS j, json_agg(name) AS names FROM users GROUP BY id`",
      output:
        "sql<{ j: { id: number; email: string | null; at: string }; names: string[] }>`SELECT json_build_object('id', id, 'email', email, 'at', created_at) AS j, json_agg(name) AS names FROM users GROUP BY id`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "overrides replace a JSON shape",
      options: options({ overrides: { types: { JSON: "Payload" } } }),
      code: "sql`SELECT to_json(pets) AS pet FROM pets`",
      output: "sql<{ pet: Payload }>`SELECT to_json(pets) AS pet FROM pets`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "a table.column override wins over its SQL type, through aliases and CTEs, and keeps the column's nullability",
      options: options({ overrides: { types: { "users.email": "Email", "public.users.tags": "Tag[]", TEXT: "Text", BIGINT: "bigint" } } }),
      code: "sql`WITH u AS (SELECT email AS e, tags, id FROM users) SELECT e, s.tags, id, name FROM u CROSS JOIN (SELECT tags, name FROM users) s`",
      output:
        "sql<{ e: Email | null; tags: Tag[]; id: bigint; name: Text }>`WITH u AS (SELECT email AS e, tags, id FROM users) SELECT e, s.tags, id, name FROM u CROSS JOIN (SELECT tags, name FROM users) s`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "an override of a foreign key types the column it references and its other foreign keys",
      options: mapped,
      code: "sql`SELECT c.id, i.customer_id FROM customers c JOIN invoices i ON i.customer_id = c.id`",
      output: "sql<{ id: CustomerId; customer_id: CustomerId }>`SELECT c.id, i.customer_id FROM customers c JOIN invoices i ON i.customer_id = c.id`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "JSON the query builds from an overridden column keeps its shape",
      options: options({ overrides: { types: { "users.name": "Name" } } }),
      code: "sql`SELECT json_build_object('name', name) AS j FROM users`",
      output: "sql<{ j: { name: string } }>`SELECT json_build_object('name', name) AS j FROM users`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "postgres.js keeps numeric[] as strings",
      options: options({ driver: "postgres" }),
      code: "sql`SELECT scores FROM users`",
      output: "sql<{ scores: string[] | null }>`SELECT scores FROM users`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "overrides, transform and fieldTransform",
      options: options({
        overrides: { types: { BIGINT: "bigint" } },
        targets: [{ tag: "sql", transform: "{type}[]", fieldTransform: "camel" }],
      }),
      code: "sql`SELECT id, created_at FROM users`",
      output: "sql<{ id: bigint; createdAt: Date }[]>`SELECT id, created_at FROM users`",
      errors: [{ messageId: "sql" }],
    },
    {
      name: "suggest instead of fixing",
      options: options({ enforceType: "suggest" }),
      code: "sql`SELECT id FROM users`",
      errors: [{ messageId: "sql", suggestions: [{ messageId: "fix", output: "sql<{ id: string }>`SELECT id FROM users`" }] }],
    },
    {
      name: "columns that share a name",
      options: options(),
      code: "sql`SELECT u.id, v.id FROM users u JOIN users v ON v.id = u.id`",
      errors: [
        {
          message:
            "columns `u.id` and `v.id` are both named `id`, and a row mapped by name keeps only the last: alias one, as in `v.id AS v_id` [duplicate-column]",
        },
      ],
    },
    {
      name: "columns that fieldTransform gives one key",
      options: options({ targets: [{ tag: "sql", fieldTransform: "camel" }] }),
      code: 'sql<{ wrong: string }>`SELECT created_at, "createdAt" FROM (SELECT created_at, created_at AS "createdAt" FROM users) t`',
      errors: [{ message: "Columns `created_at` and `createdAt` both become the key `createdAt`: alias one [duplicate-column]" }],
    },
    {
      name: "columns that share a key in every variant, though one variant has other problems",
      options: options({ targets: [{ tag: "sql", fieldTransform: "camel" }] }),
      code: 'declare const f: boolean; sql`SELECT id AS user_id, id AS "userId" ${f ? sql`` : sql`, nope`} FROM users`;',
      errors: [
        { message: "Columns `user_id` and `userId` both become the key `userId`: alias one [duplicate-column]" },
        { message: "column `nope` does not exist in `users` [unknown-column]" },
      ],
    },
    {
      name: "a row type on a statement that returns no rows is removed",
      options: options(),
      code: "sql<{ id: string }[]>`DELETE FROM users WHERE id = ${id}`; sql<{ id: string }>`UPDATE users SET name = ${name} WHERE id = ${id}`",
      output: "sql`DELETE FROM users WHERE id = ${id}`; sql`UPDATE users SET name = ${name} WHERE id = ${id}`",
      errors: [
        { message: "the statement returns no rows: remove the row type [row-type-without-rows]", column: 4, endColumn: 22 },
        { message: "the statement returns no rows: remove the row type [row-type-without-rows]" },
      ],
    },
    {
      name: "a row type on a statement without rows, as a suggestion",
      options: options({ enforceType: "suggest", rules: { "row-type-without-rows": "warn" } }),
      code: "sql<{ id: string }[]>`DELETE FROM users WHERE true`",
      errors: [{ messageId: "sql", suggestions: [{ messageId: "fix", output: "sql`DELETE FROM users WHERE true`" }] }],
    },
    {
      name: "a rule set to warn",
      options: options({ rules: { "unknown-column": "warn" } }),
      code: "sql`SELECT nope FROM users`",
      errors: [{ messageId: "sql" }],
    },
  ],
});

const typed = new RuleTester({
  languageOptions: { parser, parserOptions: { project: "tsconfig.json", tsconfigRootDir: dirname(schema), disallowAutomaticSingleRunInference: true } },
});
const file = fileURLToPath(new URL("./fixtures/file.ts", import.meta.url));
const values = "declare const sql: any; declare const n: number; declare const s: string; declare const maybe: number | null;";

typed.run("check-sql with type information", rule, {
  valid: [
    ...[
      [
        "a helper held by a const, an arrow function or a branch of ?: leaves the query unchecked",
        `interface Helper { first: unknown } declare const ids: string[]; declare const flag: boolean;
declare const sql: { (text: TemplateStringsArray, ...values: unknown[]): unknown; (value: unknown): Helper };
const list = sql(ids); const listed = () => sql(ids);
sql\`SELECT nope FROM users WHERE id IN \${list}\`;
sql\`SELECT nope FROM users WHERE id IN \${listed()}\`;
sql\`SELECT nope FROM users WHERE id IN \${flag ? sql(ids) : sql(["1"])}\`;
sql\`INSERT INTO users \${list}\`;`,
      ],
      [
        "the IN of position() and the word in a comment or a string take a value",
        `declare const sql: any; declare const s: string;
sql\`SELECT id FROM users WHERE position('a' IN \${s}) > 0 AND position(lower(\${s}) in \${s}) > 0\`;
sql\`SELECT id FROM users WHERE name = -- what comes in
\${s} AND name = 'in \${s}'\`;`,
      ],
    ].map(([name, code]) => ({ name, filename: file, options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }), code })),
    {
      name: "values the parameter takes, or whose value is not known",
      filename: file,
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: `${values} const id = "42"; let big = 1n; const { length } = "forty"; const [first] = "4x";
        sql\`SELECT id FROM users WHERE id = \${length} OR id = \${first}\`;
        sql\`SELECT id FROM users WHERE id = \${id} AND id = \${n} AND name = \${s} AND name = \${true} AND email = \${maybe} AND id = \${big}\`;
        sql\`INSERT INTO pets (id, kind, size) VALUES (\${1}, \${"cat" as "cat" | "dog"}, \${null})\`;
        sql\`SELECT id FROM users WHERE id = \${"x"}::int\`;`,
    },
    {
      name: "a fragment known only by its type, and more combinations than are checked, skip the query",
      filename: file,
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: `interface PendingQuery<T> { rows: T } declare const sql: any; declare const where: PendingQuery<unknown>; declare const f: boolean;
        sql\`SELECT nope FROM users \${where}\`;
        sql\`SELECT nope FROM users \${f ? sql\`\` : sql\`\`} \${!f ? sql\`\` : sql\`\`} \${f && f ? sql\`\` : sql\`\`} \${f || f ? sql\`\` : sql\`\`} \${(f) ? sql\`\` : sql\`\`}\`;`,
    },
    {
      name: "a string that is not well-formed UTF-16 is not judged",
      filename: file,
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: 'declare const sql: any; const s = "\\ud800"; sql`SELECT id FROM users WHERE name = ${s}`',
    },
    {
      name: "an ignored rule",
      filename: file,
      options: options({ rules: { "param-type-mismatch": "ignore" }, targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: "declare const sql: any; sql`SELECT id FROM users WHERE id = ${true}`",
    },
  ],
  invalid: [
    {
      name: "a const bound to a literal, a boolean, an enum value and null",
      filename: file,
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: `${values} const age: string = "forty"; const hasPets = true; const kind: string = "lizard";
sql\`SELECT id FROM users WHERE id > \${age} OR id = \${hasPets}\`;
sql\`INSERT INTO pets (id, kind, likes) VALUES (\${maybe}, \${kind}, \${new Date()})\`;`,
      errors: [
        { message: "parameter 1 is 'forty', which is not valid input for bigint [param-type-mismatch]", line: 2, column: 39, endColumn: 42 },
        { message: "parameter 2 is 'true', which is not valid input for bigint [param-type-mismatch]", line: 2, column: 54, endColumn: 61 },
        { message: "parameter 1 is not nullable, got null [param-type-mismatch]", line: 3 },
        { message: "parameter 2 is 'lizard', not one of 'cat', 'dog', 'hamster' [param-type-mismatch]", line: 3 },
        { message: "parameter 3 is '2024-01-02T03:04:05.000Z', which is no array literal [param-type-mismatch]", line: 3 },
      ],
    },
    {
      name: "what postgres.js throws on",
      filename: file,
      options: options({ targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: `declare const sql: any; declare const gone: string | undefined;
sql\`SELECT id FROM users WHERE name = \${gone} OR to_json(name)::jsonb = \${5n}\`;`,
      errors: [
        { message: "parameter 1 is undefined, which postgres.js does not send [param-type-mismatch]" },
        { message: "parameter 2 is 5n, which postgres.js cannot send as JSON [param-type-mismatch]" },
      ],
    },
    {
      name: "node-postgres sends undefined as null and a Date as local time",
      filename: file,
      options: options({ driver: "pg", targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: `declare const sql: any; declare const gone: number | undefined;
sql\`INSERT INTO pets (id, kind) VALUES (\${gone}, \${new Date()})\`;`,
      errors: [
        { message: "parameter 1 is not nullable, got null [param-type-mismatch]" },
        { message: "parameter 2 is '2024-01-02T03:04:05.000+00:00', not one of 'cat', 'dog', 'hamster' [param-type-mismatch]" },
      ],
    },
    {
      name: "a list helper after IN is a list of its elements, the query checked",
      filename: file,
      options: options(),
      code: `declare const sql: any; declare const ids: ("1" | "x")[];
sql<{ id: string }>\`SELECT id FROM users WHERE id IN \${sql(ids)}\`;
sql\`SELECT nope FROM users WHERE id NOT IN \${sql(["1"] as const)}\`;`,
      errors: [
        { message: "parameter 1 is 'x', which is not valid input for bigint [param-type-mismatch]" },
        { message: "column `nope` does not exist in `users` [unknown-column]" },
      ],
    },
    ...[
      ["postgres", "`IN ${sql(...)}`", "`NOT IN ${sql(...)}`"],
      ["pg", "`= ANY(${...})`", "`<> ALL(${...})`"],
    ].map(([driver, form, negated]) => ({
      name: `${driver}: a value after IN is rejected, one of unknown type is not`,
      filename: file,
      options: options({ driver, targets: [{ tag: "sql", skipTypeAnnotations: true }] }),
      code: `declare const sql: any; declare const ids: string[]; declare const anything: unknown;
sql\`SELECT id FROM users WHERE id IN \${ids} OR id IN \${anything} OR id NOT IN \${ids}\`;
const among = <T,>(list: T) => sql\`SELECT id FROM users WHERE id IN \${list}\`;
sql\`SELECT nope FROM users \${sql("users")}\`;`,
      errors: [
        { message: `the driver sends this as one parameter, which PostgreSQL does not parse after \`IN\`: use ${form} [rejected-query]` },
        { message: `the driver sends this as one parameter, which PostgreSQL does not parse after \`NOT IN\`: use ${negated} [rejected-query]` },
      ],
    })),
    ...["mysql", "SQLite"].map((dialect) => ({
      name: `${dialect}: only null is judged`,
      filename: file,
      options: [{ schema: plain, dialect, targets: [{ tag: "sql", skipTypeAnnotations: true }] }],
      code: `declare const sql: any; declare const gone: number | undefined;
sql\`INSERT INTO t (id, n) VALUES (\${null}, \${"forty"}), (1, \${gone})\`;`,
      errors: [{ message: "parameter 1 is not nullable, got null [param-type-mismatch]" }],
    })),
  ],
});
