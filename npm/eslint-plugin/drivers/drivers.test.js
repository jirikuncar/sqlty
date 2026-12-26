import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { PrismaMariaDb } from "@prisma/adapter-mariadb";
import { PrismaPg } from "@prisma/adapter-pg";
import { Decimal } from "@prisma/client/runtime/client";
import { defineContract, postgres16, postgresDriver } from "@prisma/orm-postgres/contract-builder";
import prisma8 from "@prisma/orm-postgres/runtime";
import Database from "better-sqlite3";
import mysql from "mysql2/promise";
import pg from "pg";
import postgres from "postgres";
import { createPool, sql as slonik } from "slonik";
import { createPgDriverFactory } from "@slonik/pg-driver";
import { lint, lintTyped } from "../test/lint.js";

const dsn = process.env.SQLTY_PG_DSN;
assert.ok(dsn, "SQLTY_PG_DSN names the PostgreSQL server the drivers run against");
const mysqlDsn = process.env.SQLTY_MYSQL_DSN;
assert.ok(mysqlDsn, "SQLTY_MYSQL_DSN names the MySQL server mysql2 runs against");

const schemaFile = join(mkdtempSync(join(tmpdir(), "sqlty-drivers-")), "schema.sql");
const schema = `CREATE TYPE species AS ENUM ('dog', 'cat');
CREATE TABLE t (
  i INT NOT NULL, n NUMERIC, b BOOLEAN, x TEXT, d DATE, ts TIMESTAMPTZ, u UUID, s species,
  j JSONB, ia INT[], c TEXT CHECK (c IN ('a', 'b')), iv INTERVAL
);`;

const values = {
  '"forty"': "forty",
  '"42"': "42",
  '"4.5"': "4.5",
  '"true"': "true",
  '"2024-01-02"': "2024-01-02",
  '"8f9c9a2e-0d0e-4e7a-9b1a-1a2b3c4d5e6f"': "8f9c9a2e-0d0e-4e7a-9b1a-1a2b3c4d5e6f",
  '"dog"': "dog",
  '"a"': "a",
  '"{1,2}"': "{1,2}",
  '"[1]"': "[1]",
  '"today"': "today",
  42: 42,
  4.5: 4.5,
  1: 1,
  0: 0,
  "42n": 42n,
  true: true,
  "new Date(Date.UTC(2024, 0, 2))": new Date(Date.UTC(2024, 0, 2)),
  null: null,
  undefined: undefined,
};
const queries = Object.fromEntries(
  ["i", "n", "b", "x", "d", "ts", "u", "s", "j", "ia", "c", "iv"].flatMap((column) => [
    [`${column} where`, (v) => [`SELECT 1 FROM t WHERE ${column} = `, v, ""]],
    [`${column} insert`, (v) => [`INSERT INTO t (i, ${column}) VALUES (1, `, v, ")"]],
  ]),
);
delete queries["c where"];
queries["i insert"] = (v) => ["INSERT INTO t (i) VALUES (", v, ")"];

function linted(driver) {
  const lines = [];
  const cases = [];
  for (const [written, value] of Object.entries(values)) {
    for (const [name, query] of Object.entries(queries)) {
      const [before, , after] = query();
      cases.push({ written, value, name, query });
      lines.push(`const v${cases.length} = ${written}; sql\`${before}\${v${cases.length}}${after}\`;`);
    }
  }
  const found = lintTyped(`declare const sql: any;\n${lines.join("\n")}`, {
    schema: schemaFile,
    driver,
    rules: { "literal-write": "ignore" },
    targets: [{ tag: "sql", skipTypeAnnotations: true }],
  });
  const fatal = found.find((message) => message.fatal || !message.message.endsWith("[param-type-mismatch]"));
  assert.equal(fatal, undefined, fatal?.message);
  const flagged = new Set(found.map((message) => message.line - 2));
  return cases.map((each, i) => ({ ...each, reported: flagged.has(i) }));
}

/**
 * Cases whose failure is not reported. Date, time and interval text is judged only when it
 * holds no value at all, as `sqlty check` does: a string, a number or bigint as its digits,
 * some of which are dates (`20240102`), and a `Date` as text an interval may hold. postgres.js
 * 3.4 sends any value of a `boolean` parameter as `'t'` or `'f'`, so its values are not judged.
 */
const lenient = {
  pg: /^(d|ts|iv) \w+ (".*"|\d.*|new Date.*)$/,
  postgres: /^((d|ts) \w+ (".*"|\d+n)|iv \w+ (".*"|new Date.*)|b .*)$/,
};

async function differences(driver, run) {
  const found = [];
  for (const { written, value, name, query, reported } of linted(driver)) {
    const [before, sent, after] = query(value);
    let failed = false;
    try {
      await run(before, sent, after);
    } catch (error) {
      failed = error.message;
    }
    if (reported ? !failed : failed && !lenient[driver].test(`${name} ${written}`)) found.push(`${name} ${written}: ${reported ? "reported" : "not reported"}, ${failed || "runs"}`);
  }
  return found;
}

test("the plugin reports what node-postgres and postgres.js reject, and only that", async (t) => {
  writeFileSync(schemaFile, schema);
  t.after(() => rmSync(dirname(schemaFile), { recursive: true }));
  const setup = new pg.Client({ connectionString: dsn });
  await setup.connect();
  await setup.query("DROP SCHEMA IF EXISTS eslint_drivers CASCADE; CREATE SCHEMA eslint_drivers");
  await setup.query(`SET search_path TO eslint_drivers; ${schema}`);
  await setup.end();
  const options = "-c search_path=eslint_drivers";

  const client = new pg.Client({ connectionString: dsn, options });
  await client.connect();
  const sql = postgres(dsn, { connection: { options }, onnotice: () => {}, max: 1 });
  try {
    const rollback = new Error("rollback");
    const viaPg = async (before, value, after) => {
      await client.query("BEGIN");
      try {
        await client.query(`${before}$1${after}`, [value]);
      } finally {
        await client.query("ROLLBACK");
      }
    };
    const viaPostgres = (before, value, after) =>
      sql
        .begin(async (tx) => {
          await tx.unsafe(`${before}$1${after}`, [value]);
          throw rollback;
        })
        .catch((error) => {
          if (error !== rollback) throw error;
        });
    assert.deepEqual(await differences("pg", viaPg), []);
    assert.deepEqual(await differences("postgres", viaPostgres), []);
  } finally {
    await client.end();
    await sql.end();
    const teardown = new pg.Client({ connectionString: dsn });
    await teardown.connect();
    await teardown.query("DROP SCHEMA eslint_drivers CASCADE");
    await teardown.end();
  }
});

test("the plugin reports what fragments postgres.js composes break, and only that", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "sqlty-fragments-"));
  const file = join(dir, "schema.sql");
  writeFileSync(file, "CREATE TABLE person (id INT PRIMARY KEY, age INT NOT NULL);");
  t.after(() => rmSync(dir, { recursive: true }));
  const code = (table) => `const olderThan = (x: number) => sql\`AND age > \${x}\`;
const cond = sql\`WHERE age > \${1}\`;
export const direct = () => sql\`SELECT id FROM ${table} \${sql\`WHERE age > \${1}\`}\`;
export const viaConst = () => sql\`SELECT id FROM ${table} \${cond}\`;
export const ternary = (age?: number) => sql\`SELECT id FROM ${table} \${age ? sql\`WHERE age > \${age}\` : sql\`\`}\`;
export const partial = (on: boolean) => sql\`SELECT id FROM ${table} WHERE id IS NOT NULL \${on ? olderThan(50) : sql\`\`}\`;`;
  const reported = (table) => lint(`declare const sql: any;\n${code(table)}`, { schema: file, targets: [{ tag: "sql", skipTypeAnnotations: true }] });
  assert.deepEqual(reported("person"), []);
  assert.deepEqual(
    reported("persn").map((message) => [message.line, message.message]),
    [2, 3, 4, 5].map((line) => [line + 2, "table `persn` is not defined in the schema; did you mean `person`? [unknown-table]"]),
  );

  const setup = new pg.Client({ connectionString: dsn });
  await setup.connect();
  await setup.query("DROP SCHEMA IF EXISTS eslint_fragments CASCADE; CREATE SCHEMA eslint_fragments; CREATE TABLE eslint_fragments.person (id INT PRIMARY KEY, age INT NOT NULL)");
  await setup.end();
  const sql = postgres(dsn, { connection: { options: "-c search_path=eslint_fragments" }, onnotice: () => {}, max: 1 });
  try {
    const olderThan = (x) => sql`AND age > ${x}`;
    const cond = sql`WHERE age > ${1}`;
    for (const age of [undefined, 3]) {
      await sql`SELECT id FROM person ${sql`WHERE age > ${1}`}`;
      await sql`SELECT id FROM person ${cond}`;
      await sql`SELECT id FROM person ${age ? sql`WHERE age > ${age}` : sql``}`;
      await sql`SELECT id FROM person WHERE id IS NOT NULL ${age ? olderThan(50) : sql``}`;
      await assert.rejects(sql`SELECT id FROM persn ${age ? sql`WHERE age > ${age}` : sql``}`, /relation "persn" does not exist/);
    }
  } finally {
    await sql.end();
    const teardown = new pg.Client({ connectionString: dsn });
    await teardown.connect();
    await teardown.query("DROP SCHEMA eslint_fragments CASCADE");
    await teardown.end();
  }
});

/** The row type the plugin writes for `query` in `dialect`, by column, as TypeScript text. */
function rowTypes(dialect, schema, query, driver) {
  const dir = mkdtempSync(join(tmpdir(), "sqlty-rows-"));
  const file = join(dir, "schema.sql");
  writeFileSync(file, schema);
  try {
    const [found] = lint(`declare const sql: any;\nsql\`${query}\`;`, { schema: file, dialect, driver });
    const members = /^Query is missing its row type: \{ (.*) \}(?:\[\])? \[stale-rewrite\]$/.exec(found.message)[1].split(/; (?=\w+: )/);
    return Object.fromEntries(members.map((member) => /^(\w+): (.*)$/.exec(member).slice(1)));
  } finally {
    rmSync(dir, { recursive: true });
  }
}

/** Whether `value` is one of the TypeScript type `type`, a union of the types the plugin writes. */
function holds(value, type) {
  return type.split(" | ").some((member) => {
    if (member === "unknown") return true;
    if (member === "null") return value === null;
    if (member.endsWith("[]")) return Array.isArray(value) && value.every((element) => holds(element, member.slice(0, -2)));
    if (member.endsWith(").Decimal")) return Decimal.isDecimal(value);
    if (["Date", "Buffer", "Uint8Array"].includes(member)) return value instanceof globalThis[member];
    if (/^'.*'$/.test(member)) return value === member.slice(1, -1);
    if (/^\{.*\}$/.test(member)) return typeof value === "object" && value !== null && !Array.isArray(value);
    return typeof value === member;
  });
}

function mismatches(types, rows) {
  return rows.flatMap((row) => Object.entries(row).filter(([name, value]) => !holds(value, types[name])).map(([name, value]) => `${name}: ${String(value)} is not ${types[name]}`));
}

test("the row types the plugin writes for mysql2 and better-sqlite3 hold the values they return", async () => {
  const mysqlSchema = `CREATE TABLE person (
  id INT AUTO_INCREMENT PRIMARY KEY, first_name VARCHAR(100) NOT NULL, is_active TINYINT(1) NOT NULL,
  balance DECIMAL(10, 2), big BIGINT, small SMALLINT UNSIGNED, score DOUBLE, born DATETIME, day DATE,
  at TIMESTAMP NULL, t TIME, y YEAR, kind ENUM('a', 'b') NOT NULL, tags SET('x', 'y'), doc JSON,
  raw BLOB, bits BIT(3), ok BOOLEAN, notes TEXT
);`;
  const mysqlQuery = "SELECT id, first_name, is_active, balance, big, small, score, born, day, at, t, y, kind, tags, doc, raw, bits, ok, notes, JSON_OBJECT('n', id) AS o, COUNT(*) OVER () AS total FROM person";
  const connection = await mysql.createConnection(mysqlDsn);
  try {
    await connection.query("DROP TABLE IF EXISTS person");
    await connection.query(mysqlSchema);
    await connection.query(`INSERT INTO person VALUES
      (DEFAULT, 'Ada', 1, 1.50, 9007199254740993, 7, 1.5, '2024-01-02 03:04:05', '2024-01-02', '2024-01-02 03:04:05', '03:04:05', 2024, 'a', 'x,y', '{"a": 1}', x'01', b'101', TRUE, 'note'),
      (DEFAULT, 'Bob', 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, 'b', NULL, NULL, NULL, NULL, NULL, NULL)`);
    const types = rowTypes("mysql", mysqlSchema, mysqlQuery);
    assert.deepEqual(mismatches(types, (await connection.query(mysqlQuery))[0]), []);
    assert.deepEqual(mismatches(types, (await connection.execute(mysqlQuery))[0]), []);
  } finally {
    await connection.query("DROP TABLE IF EXISTS person");
    await connection.end();
  }

  const sqliteSchema = `CREATE TABLE person (
  id INTEGER PRIMARY KEY, first_name TEXT NOT NULL, age INTEGER, score REAL, active BOOLEAN NOT NULL,
  born DATETIME, day DATE, balance DECIMAL(10, 2), raw BLOB, code VARCHAR(10), doc JSON, big BIGINT, y YEAR, bits BIT
);`;
  const sqliteQuery = "SELECT id, first_name, age, score, active, born, day, balance, raw, code, doc, big, y, bits, json_object('n', id) AS o, COUNT(*) OVER () AS total FROM person";
  const dir = mkdtempSync(join(tmpdir(), "sqlty-sqlite-"));
  const db = new Database(join(dir, "probe.db"));
  try {
    db.exec(sqliteSchema);
    db.exec(`INSERT INTO person VALUES
      (1, 'Ada', 36, 1.5, TRUE, '2024-01-02 03:04:05', '2024-01-02', 1.5, x'01', 'c', '{"a": 1}', 9007199254740993, 2024, 'b101'),
      (2, 'Bob', NULL, NULL, FALSE, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL)`);
    const types = rowTypes("sqlite", sqliteSchema, sqliteQuery);
    assert.deepEqual(mismatches(types, db.prepare(sqliteQuery).all()), []);
  } finally {
    db.close();
    rmSync(dir, { recursive: true });
  }
});

/** A Prisma 7 client of `provider` with one model, generated next to this file so that it finds its runtime. */
function prismaClient(t, provider, adapter) {
  const dir = mkdtempSync(join(dirname(fileURLToPath(import.meta.url)), "prisma-"));
  t.after(() => rmSync(dir, { recursive: true }));
  writeFileSync(
    join(dir, "schema.prisma"),
    `generator client {\n  provider = "prisma-client-js"\n  output = "./client"\n}\ndatasource db {\n  provider = "${provider}"\n}\nmodel Person {\n  id Int @id\n}\n`,
  );
  const require = createRequire(import.meta.url);
  const cli = join(dirname(require.resolve("prisma/package.json")), "build/index.js");
  execFileSync(process.execPath, [cli, "generate", "--schema", join(dir, "schema.prisma")], { cwd: dir, stdio: "pipe" });
  const { PrismaClient } = require(join(dir, "client"));
  const client = new PrismaClient({ adapter });
  t.after(() => client.$disconnect());
  return client;
}

const pgColumns = {
  i2: "1::int2", i4: "1", i8: "9007199254740993::int8", o: "1::oid", f4: "1.5::float4", f8: "1.5::float8", n: "1.5", m: "1::money", b: "true", x: "'a'::text", v: "'a'::varchar(3)", nm: "current_database()",
  by: "'a'::bytea", u: "gen_random_uuid()", d: "'2024-01-02'::date", ti: "'10:00'::time", tz: "'10:00+00'::timetz", ts: "'2024-01-02 03:04'::timestamp", tt: "now()", js: "'[1]'::jsonb", jo: "json_build_object('a', 1)",
  ip: "'1.1.1.1'::inet", bi: "B'101'::bit(3)", xm: "'<a/>'::xml", s: "'dog'::species", sa: "ARRAY['dog'::species]", ia: "ARRAY[1]", la: "ARRAY[1::int8]", na: "ARRAY[1.5]", da: "ARRAY[now()]", ua: "ARRAY[gen_random_uuid()]", xa: "ARRAY['a'::text]", ba: "ARRAY['a'::bytea]", nl: "NULLIF(1, 1)",
};

test("the row types the plugin writes for Prisma 7 hold the values it returns from PostgreSQL", async (t) => {
  const setup = new pg.Client({ connectionString: dsn });
  await setup.connect();
  await setup.query("DROP TYPE IF EXISTS species; CREATE TYPE species AS ENUM ('dog', 'cat')");
  try {
    const client = prismaClient(t, "postgresql", new PrismaPg({ connectionString: dsn }));
    const query = `SELECT ${Object.entries(pgColumns).map(([name, value]) => `${value} AS ${name}`).join(", ")}`;
    const types = rowTypes("postgres", "CREATE TYPE species AS ENUM ('dog', 'cat');", query, "prisma");
    assert.deepEqual(Object.keys(types), Object.keys(pgColumns));
    assert.deepEqual(mismatches(types, await client.$queryRawUnsafe(query)), []);
    for (const value of ["'1 day'::interval", "'(1,2)'::point", "'[1,2)'::int4range", "'08:00:2b:01:02:03'::macaddr", "to_tsvector('a')", "ARRAY['10:00+00'::timetz]", "ARRAY[ARRAY[1]]", "pg_advisory_lock_shared(1)", "'a'::\"char\""]) {
      const unread = `SELECT ${value} AS v`;
      await assert.rejects(client.$queryRawUnsafe(unread), undefined, unread);
      assert.throws(() => rowTypes("postgres", "", unread, "prisma"), undefined, unread);
      assert.equal(await client.$executeRawUnsafe(unread), 1, unread);
    }
  } finally {
    await setup.query("DROP TYPE species");
    await setup.end();
  }
});

test("the row types the plugin writes for Prisma 7 hold the values it returns from MySQL", async (t) => {
  const table = `CREATE TABLE prisma_row (
  id INT PRIMARY KEY, active TINYINT(1) NOT NULL, ok BOOLEAN NOT NULL, balance DECIMAL(10, 2), big BIGINT, small SMALLINT UNSIGNED, wide INT UNSIGNED,
  score DOUBLE, born DATETIME, day DATE, t TIME, y YEAR, kind ENUM('a', 'b') NOT NULL, tags SET('x', 'y'), doc JSON, raw BLOB, bits BIT(3), place POINT
);`;
  const query = "SELECT id, active, ok, balance, big, small, wide, score, born, day, t, y, kind, tags, doc, raw, bits, place, id = 1 AS same, id + 1 AS next, 1 AS one, COALESCE(id, 0) AS some, COUNT(*) OVER () AS total, MAX(id) OVER () AS top, (SELECT MAX(tags) FROM prisma_row) AS most, COALESCE(tags, 'x') AS other FROM prisma_row";
  const connection = await mysql.createConnection(mysqlDsn);
  const { hostname, port, username, password, pathname } = new URL(mysqlDsn);
  const adapter = new PrismaMariaDb({ host: hostname, port: Number(port), user: username, password, database: pathname.slice(1), allowPublicKeyRetrieval: true });
  try {
    await connection.query("DROP TABLE IF EXISTS prisma_row");
    await connection.query(table);
    await connection.query(`INSERT INTO prisma_row VALUES
      (1, 1, TRUE, 1.50, 9007199254740993, 7, 4000000000, 1.5, '2024-01-02 03:04:05', '2024-01-02', '03:04:05', 2024, 'a', 'x,y', '{"a": 1}', x'01', b'101', POINT(1, 2)),
      (2, 0, FALSE, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, 'b', NULL, NULL, NULL, NULL, NULL)`);
    const client = prismaClient(t, "mysql", adapter);
    assert.deepEqual(mismatches(rowTypes("mysql", table, query, "prisma"), await client.$queryRawUnsafe(query)), []);
  } finally {
    await connection.query("DROP TABLE IF EXISTS prisma_row");
    await connection.end();
  }
});

const samples = {
  bool: "true", int2: "7::int2", int4: "7", int8: "9007199254740993::int8", oid: "7::oid", float8: "1.5::float8", numeric: "1.5", bytea: "'a'::bytea", json: "'{\"a\": 1}'::json",
  date: "'2024-01-02'::date", time: "'03:04:05'::time", timetz: "'03:04:05+01'::timetz", timestamp: "'2024-01-02 03:04:05'::timestamp", timestamptz: "'2024-01-02 03:04:05+01'::timestamptz", interval: "'1 day'::interval",
};
/** The codecs that need no `Temporal` global, each with whether a value it returns is one it means. */
const codecs = {
  "pg/bool@1": (v) => typeof v === "boolean",
  "pg/int4@1": Number.isSafeInteger,
  "pg/int8@1": (v) => typeof v === "bigint",
  "pg/float8@1": Number.isFinite,
  "pg/numeric-bignumber@1": (v) => !Number.isNaN(Number(v)),
  "pg/bytea@1": (v) => Buffer.from(v).toString() === "a",
  "pg/json@1": (v) => typeof v === "object",
  "pg/date-string@1": () => true,
  "pg/time-string@1": () => true,
  "pg/timetz@1": () => true,
  "pg/timestamp-date@1": () => true,
  "pg/timestamptz-date@1": () => true,
  "pg/interval@1": () => true,
};

test("the plugin reports the columns Prisma 8 decodes wrongly, and only those", async (t) => {
  const contract = defineContract({ requiredCapabilities: [...postgres16, ...postgresDriver] }, ({ field, model, type }) => ({ models: { P: model("P", { fields: { id: field.column(type.Int()).id() } }) } }));
  const db = prisma8({ contract, url: dsn });
  t.after(() => db.close());
  const pairs = Object.entries(codecs).flatMap(([codec, means]) => Object.entries(samples).map(([name, value]) => ({ codec, means, name, value })));
  const dir = mkdtempSync(join(tmpdir(), "sqlty-prisma8-"));
  t.after(() => rmSync(dir, { recursive: true }));
  writeFileSync(join(dir, "schema.sql"), "");
  const found = lint(pairs.map(({ codec, value }) => `db.raw.sql\`SELECT ${value} AS v\`.returnsRow({ v: ${JSON.stringify(codec)} });`).join("\n"), {
    schema: join(dir, "schema.sql"),
    driver: "prisma-8",
    targets: [{ tag: "db.raw.sql" }],
  });
  const flagged = new Set(found.map((message) => message.line - 1));
  const differences = [];
  for (const [i, { codec, means, name, value }] of pairs.entries()) {
    const text = `SELECT ${value} AS v`;
    let right = false;
    try {
      const [row] = await db.query(db.raw.sql(Object.assign([text], { raw: [text] })).returnsRow({ v: codec }).build());
      right = means(row.v);
    } catch {}
    if (right === flagged.has(i)) differences.push(`${codec} ${name}: ${right ? "decoded" : "not decoded"}`);
  }
  assert.deepEqual(differences, []);
});

test("each Slonik token has the type its definition casts it to", async (t) => {
  const tokens = {
    date: "sql.date(new Date(0))", timestamp: "sql.timestamp(new Date(0))", interval: "sql.interval({ days: 1 })", uuid: 'sql.uuid("8f9c9a2e-0d0e-4e7a-9b1a-1a2b3c4d5e6f")', json: "sql.json({ a: 1 })", jsonb: "sql.jsonb({ a: 1 })",
  };
  const pool = await createPool(dsn, { driverFactory: createPgDriverFactory() });
  t.after(() => pool.end());
  for (const [name, token] of Object.entries(tokens)) {
    const value = new Function("sql", `return ${token}`)(slonik);
    const { fields } = await pool.query(slonik.unsafe`SELECT ${value} AS v`);
    const { rows } = await pool.query(slonik.unsafe`SELECT pg_typeof(${value})::text AS v`);
    assert.equal(fields.length, 1);
    assert.match(rows[0].v, name === "timestamp" ? /^timestamp with time zone$/ : new RegExp(`^${name}$`));
  }
});

test("the plugin knows the values and the SQL each library interpolates by their types", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "sqlty-types-"));
  t.after(() => rmSync(dir, { recursive: true }));
  writeFileSync(join(dir, "schema.sql"), "CREATE TABLE t (id INT);");
  const reported = (driver, tag, imports, value) => {
    const found = lintTyped(`${imports}\n${tag}\`SELECT nope FROM t WHERE \${${value}}\`;`, { schema: join(dir, "schema.sql"), driver, targets: [{ tag }] });
    assert.equal(found.some((message) => message.fatal), false);
    return found.length > 0;
  };
  const slonikImport = 'import { sql as own } from "slonik"; const tag = own;';
  const values = ["own.date(new Date(0))", "own.timestamp(new Date(0))", "own.interval({ days: 1 })", 'own.uuid("u")', "own.json({})", "own.jsonb({})", 'own.binary(Buffer.from("a"))', 'own.array([1], "int4")', "1"];
  const fragments = ['own.identifier(["a"])', "own.join([1], own.fragment`, `)", 'own.unnest([[1]], ["int4"])', "own.and([true])", "own.or([true])", "own.literalValue('a')"];
  assert.deepEqual(values.filter((value) => !reported("slonik", "tag.unsafe", slonikImport, value)), []);
  assert.deepEqual(fragments.filter((value) => reported("slonik", "tag.unsafe", slonikImport, value)), []);
  const prismaImport = 'import { empty, join, raw, sqltag } from "@prisma/client/runtime/client"; declare const prisma: any;';
  assert.deepEqual(["empty", "join([1])", 'raw("a")', "sqltag`a`"].filter((value) => reported("prisma", "prisma.$queryRaw", prismaImport, value)), []);
  assert.equal(reported("prisma", "prisma.$queryRaw", prismaImport, "1"), true);
  const prisma8Import = 'import { param } from "@prisma/orm-postgres/runtime"; declare const db: any;';
  assert.deepEqual(['param(1, { codecId: "pg/int4@1" })', '"a"', "1n"].filter((value) => !reported("prisma-8", "db.raw.sql", prisma8Import, value)), []);
});
