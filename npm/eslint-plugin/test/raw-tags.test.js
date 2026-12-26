import { file, rule, schema, tester, typed } from "./lint.js";

const options = (driver, tags) => [{ schema, driver, targets: tags.map((tag) => ({ tag })) }];
const slonik = options("slonik", ["sql.type()", "sql.typeAlias()", "sql.unsafe"]);
const prisma = options("prisma", ["prisma.$queryRaw"]);
const prisma8 = options("prisma-8", ["db.raw.sql"]);
const nope = "column `nope` does not exist in `users` [unknown-column]";

tester.run("raw tags", rule, {
  valid: [
    {
      name: "a call tag that no target names, computed, nested or called twice",
      options: slonik,
      code: 'sql.other(User)`SELECT nope FROM users`; sql["type"](User)`SELECT nope FROM users`; sql.type(User)(1)`SELECT nope FROM users`; sql.type(User).x`SELECT nope FROM users`;',
    },
    {
      name: "a fragment is not a statement, wherever it is used",
      options: options("slonik", ["/sql\\..*/"]),
      code: "const where = sql.fragment`WHERE nope = 1`; sql.and([sql.fragment`nope = 1`]);",
    },
    {
      name: "a call of the tag's object leaves the query unchecked, through a const too",
      options: slonik,
      code: "const table = sql.identifier([name]); sql.unsafe`SELECT nope FROM ${sql.identifier(['users'])}`; sql.type(User)`SELECT nope FROM users ${table}`;",
    },
    {
      name: "Prisma helpers leave the query unchecked",
      options: prisma,
      code: "const where = Prisma.sql`WHERE nope`; prisma.$queryRaw`SELECT nope FROM users ${where}`; prisma.$queryRaw`SELECT nope FROM users ${Prisma.empty}`; prisma.$queryRaw`SELECT nope FROM users WHERE id IN (${Prisma.join(ids)})`;",
    },
    {
      name: "Prisma helpers behind a condition, a cast or an arrow function leave the query unchecked",
      options: prisma,
      code: `const cond = id ? Prisma.sql\`WHERE nope\` : Prisma.empty; const make = () => Prisma.sql\`WHERE nope\`; const loop = a ? loop : loop;
prisma.$queryRaw\`SELECT nope FROM users \${id ? Prisma.sql\`WHERE nope\` : Prisma.empty}\`; prisma.$queryRaw\`SELECT nope FROM users \${cond}\`;
prisma.$queryRaw\`SELECT nope FROM users \${where ?? Prisma.empty}\`; prisma.$queryRaw\`SELECT nope FROM users \${make()}\`; prisma.$queryRaw\`SELECT nope FROM users \${(Prisma.empty as any)!}\`;`,
    },
    {
      name: "$executeRaw answers a count, whatever type its columns have",
      options: options("prisma", ["prisma.$executeRaw"]),
      code: "prisma.$executeRaw`SELECT pg_advisory_xact_lock(1)`; prisma.$executeRaw`DELETE FROM users WHERE id = 1 RETURNING id`;",
    },
    {
      name: "a row type as an Array, and Decimal by its imported name",
      options: prisma,
      code: 'import { Decimal } from "@prisma/client/runtime/client"; prisma.$queryRaw<Array<{ id: bigint; balance: Decimal }>>`SELECT id, balance FROM users`;',
    },
    {
      name: "a Prisma 8 query with its columns is SQL inside another",
      options: prisma8,
      code: 'db.raw.sql`SELECT nope FROM (${db.raw.sql`SELECT id FROM users`.returnsRow({ id: "pg/int8@1" })}) AS t`;',
    },
    {
      name: "a row declared as the query returns it",
      options: prisma8,
      code: 'db.raw.sql`SELECT id, email FROM users`.returnsRow({ id: "pg/int8@1", "email": { codecId: "pg/text@1", nullable: true } }).build();',
    },
    {
      name: "entries that are not literals, and those a spread may replace",
      options: prisma8,
      code: 'db.raw.sql`SELECT id, email FROM users`.returnsRow({ id: "pg/int4@1", ...row, [key]: "pg/int4@1", email: codec, name() {} }); db.raw.sql`SELECT id FROM users`.returnsRow({ id: { codecId: "pg/int4@1", ...more } }); db.raw.sql`SELECT id FROM users`.returnsRow({ id: 1 }); db.raw.sql`SELECT email FROM users`.returnsRow({ email: { codecId: "pg/text@1", nullable: maybe } }); db.raw.sql`SELECT id FROM users`.returnsRow(row); db.raw.sql`SELECT id FROM users`.returnsRow(); db.raw.sql`SELECT id FROM users`[returnsRow]({ id: "pg/int4@1" }); run(db.raw.sql`SELECT id FROM users`); db.raw.sql`SELECT id FROM users`.build;',
    },
    {
      name: "an expression of raw SQL is not a statement",
      options: prisma8,
      code: 'db.raw.sql`lower(nope)`.returns("pg/text@1");',
    },
  ],
  invalid: [
    {
      name: "the statement of a call tag is checked, its arguments and row type are not",
      options: slonik,
      code: 'sql.type(z.object({ nope: z.string() }))`SELECT nope FROM users`; sql.typeAlias("row")`SELECT nope FROM users`; sql.unsafe`SELECT nope FROM users`;',
      errors: [{ message: nope }, { message: nope }, { message: nope }],
    },
    {
      name: "an interpolated fragment is spliced in",
      options: slonik,
      code: "const where = sql.fragment`WHERE nope = ${1}`; sql.type(User)`SELECT id FROM users ${where}`;",
      errors: [{ message: nope, column: 34 }],
    },
    {
      name: "$queryRaw returns an array of rows",
      options: prisma,
      code: "prisma.$queryRaw`SELECT id, balance FROM users`;",
      output: 'prisma.$queryRaw<{ id: bigint; balance: import("@prisma/client/runtime/client").Decimal }[]>`SELECT id, balance FROM users`;',
      errors: [{ message: 'Query is missing its row type: { id: bigint; balance: import("@prisma/client/runtime/client").Decimal }[] [stale-rewrite]' }],
    },
    {
      name: "a declared column is rewritten, one the query does not return is not",
      options: prisma8,
      code: 'db.raw.sql`SELECT id, email FROM users`.returnsRow({ ...row, id: /* key */ ("pg/int4@1"), "email": "pg/text@1", nope: "pg/text@1" }).build();',
      output: 'db.raw.sql`SELECT id, email FROM users`.returnsRow({ ...row, id: /* key */ ("pg/int8@1"), "email": { codecId: "pg/text@1", nullable: true }, nope: "pg/text@1" }).build();',
      errors: [
        { message: "column `id` is BIGINT, which `pg/int4@1` does not decode: declare `pg/int8@1` [column-type-mismatch]", column: 62 },
        { message: "column `email` can be NULL: declare `nullable: true` [nullable-mismatch]" },
        { message: "`nope` in `returnsRow` matches no column of the query [column-name-mismatch]" },
      ],
    },
  ],
});

typed.run("raw tags with type information", rule, {
  valid: [
    {
      name: "a token of unknown SQL leaves the query unchecked, a value token is a cast",
      filename: file,
      options: slonik,
      code: `type UuidSqlToken = { readonly value: string }; type ListSqlToken = { readonly members: string }; type User = {};
declare const sql: any; declare const id: UuidSqlToken; declare const list: ListSqlToken | null;
sql.type(1)\`SELECT nope FROM users WHERE \${list}\`;
sql.type(1)\`SELECT \${id} AS id\`;`,
    },
    {
      name: "Prisma 8 leaves an interpolation that is no value unchecked",
      filename: file,
      options: prisma8,
      code: `declare const db: any; declare const at: Date;
db.raw.sql\`SELECT nope FROM users WHERE created_at = \${at}\`;`,
    },
  ],
  invalid: [
    {
      name: "what Slonik throws on, but not a value token",
      filename: file,
      options: slonik,
      code: `type UuidSqlToken = { readonly value: string }; declare const sql: any; declare const id: UuidSqlToken; declare const at: string | undefined; declare const born: Date;
sql.type(1)\`SELECT id FROM users WHERE id = \${id}\`;
sql.type(1)\`SELECT id FROM users WHERE created_at = \${at}\`;
sql.type(1)\`SELECT id FROM users WHERE created_at = \${born}\`;`,
      errors: [{ message: "parameter 1 is undefined, which Slonik does not send [param-type-mismatch]" }, { message: "parameter 1 is a Date, which Slonik does not send [param-type-mismatch]" }],
    },
    {
      name: "Prisma 8 checks a query of values",
      filename: file,
      options: prisma8,
      code: `declare const db: any; declare const kind: "a" | "b"; declare const on: boolean;
db.raw.sql\`SELECT nope FROM users WHERE name = \${kind} AND \${on} AND id = \${1n}\`;`,
      errors: [{ message: nope }],
    },
  ],
});
