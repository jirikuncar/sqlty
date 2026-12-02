import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { Linter } from "eslint";
import parser from "@typescript-eslint/parser";
import pg from "pg";
import postgres from "postgres";
import plugin from "../index.js";

const dsn = process.env.SQLTY_PG_DSN;
assert.ok(dsn, "SQLTY_PG_DSN names the PostgreSQL server the drivers run against");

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
