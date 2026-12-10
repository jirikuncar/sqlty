import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { Linter } from "eslint";
import parser from "@typescript-eslint/parser";
import Database from "better-sqlite3";
import mysql from "mysql2/promise";
import pg from "pg";
import postgres from "postgres";
import plugin from "../index.js";

const dsn = process.env.SQLTY_PG_DSN;
assert.ok(dsn, "SQLTY_PG_DSN names the PostgreSQL server the drivers run against");
const mysqlDsn = process.env.SQLTY_MYSQL_DSN;
assert.ok(mysqlDsn, "SQLTY_MYSQL_DSN names the MySQL server mysql2 runs against");

const fixtures = fileURLToPath(new URL("../test/fixtures/", import.meta.url));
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
  const linter = new Linter();
  const found = linter.verify(
    `declare const sql: any;\n${lines.join("\n")}`,
    {
      files: ["**/*.ts"],
      languageOptions: { parser, parserOptions: { project: "tsconfig.json", tsconfigRootDir: fixtures, disallowAutomaticSingleRunInference: true } },
      plugins: { sqlty: plugin },
      rules: {
        "sqlty/check-sql": [
          "error",
          { schema: schemaFile, driver, rules: { "literal-write": "ignore" }, targets: [{ tag: "sql", skipTypeAnnotations: true }] },
        ],
      },
    },
    fixtures + "file.ts",
  );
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
  const lint = (table) =>
    new Linter().verify(
      `declare const sql: any;\n${code(table)}`,
      {
        files: ["**/*.ts"],
        languageOptions: { parser },
        plugins: { sqlty: plugin },
        rules: { "sqlty/check-sql": ["error", { schema: file, targets: [{ tag: "sql", skipTypeAnnotations: true }] }] },
      },
      fixtures + "file.ts",
    );
  assert.deepEqual(lint("person"), []);
  assert.deepEqual(
    lint("persn").map((message) => [message.line, message.message]),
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
function rowTypes(dialect, schema, query) {
  const dir = mkdtempSync(join(tmpdir(), "sqlty-rows-"));
  const file = join(dir, "schema.sql");
  writeFileSync(file, schema);
  try {
    const [found] = new Linter().verify(
      `declare const sql: any;\nsql\`${query}\`;`,
      { files: ["**/*.ts"], languageOptions: { parser }, plugins: { sqlty: plugin }, rules: { "sqlty/check-sql": ["error", { schema: file, dialect }] } },
      fixtures + "file.ts",
    );
    const members = /^Query is missing its row type: \{ (.*) \} \[stale-rewrite\]$/.exec(found.message)[1].split(/; (?=\w+: )/);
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
    if (member === "Date" || member === "Buffer") return value instanceof globalThis[member];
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
