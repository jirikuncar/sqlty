import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { test } from "node:test";

import { load } from "../npm/wasm/engine.js";
import { load as loadGo } from "../docs/assets/playground/go.js";
import { lint, settingsOf } from "../docs/assets/playground/typescript.js";

globalThis.self = globalThis;
await import("../docs/assets/playground/templates.js");
const Worker = self.customTSWorkerFactory(class {}, { typescript: createRequire(import.meta.url)("../npm/node_modules/typescript") });
const ask = await load(await readFile(new URL("../npm/wasm/sqlty_wasm.wasm", import.meta.url)));
const goWasm = await readFile(new URL("../docs/assets/playground/sqlty_go.wasm", import.meta.url));
const vet = await loadGo(new Response(goWasm, { headers: { "content-type": "application/wasm" } }));
const schema = `CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
CREATE TYPE address AS (street TEXT, city TEXT);
CREATE TABLE contacts (id INTEGER PRIMARY KEY, home address NOT NULL);`;

const rules = (found) => found.diagnostics.map(({ rule }) => rule).sort();

const python = (sql, rowType) => {
  const wrapper = rowType ? "SQL[tuple[int]]" : "SQL";
  const source = `from sqlty import SQL\nq = ${wrapper}(${JSON.stringify(`--sql\n${sql}`)})\n`;
  return rules(ask({ op: "analyze", source, schema, dialect: "postgres" }));
};

const typescript = async (sql, rowType) => {
  const tag = rowType === true ? "sql<{ id: number }>" : rowType ? `sql<${rowType}>` : "sql";
  const source = `declare const sql: any;\n${tag}\`${sql}\`;\n`;
  const settings = { engine: ask, schema: { key: "hosts", text: () => schema }, ...settingsOf({ dialect: "postgres" }) };
  return rules(lint(source, await new Worker().templates(source), settings));
};

const go = (sql, rowType) => {
  const row = rowType ? "int32" : "sqlty.NoRows";
  const source = `package q\n\nimport "github.com/jirikuncar/sqlty/go"\n\nvar q = sqlty.SQL[${row}, sqlty.NoParams](\`${sql}\`)\n`;
  return rules(vet(source, (request) => ask({ ...request, schema, config: "" })));
};

const QUERIES = [
  ["SELECT id FROM users", true, []],
  ["SELECT id FROM userz", true, ["unknown-table"]],
  ["SELECT nme FROM users", true, ["unknown-column"]],
  ["SELECT nosuch(id) FROM users", true, ["unknown-function"]],
  ["SELECT id::mood FROM users", true, ["unknown-type"]],
  ["SELECT id FROM users GROUP BY name", true, ["ungrouped-column"]],
  ["SELEC 1", true, ["unparsed-query"]],
  ["SELECT id FROM users WHERE name = $1 AND id > $3", true, ["rejected-query"]],
  ["INSERT INTO users (name) VALUES ('a') RETURNING id", true, ["insert-missing-column"]],
  ["INSERT INTO users (id, name) VALUES (1, 'a')", true, ["row-type-without-rows"]],
  ["DELETE FROM users WHERE id = 1", false, []],
  ["UPDATE users SET name = 'a'", false, ["missing-where"]],
];

test("a composite column is a tuple in Python, text in TypeScript and a struct in Go", async () => {
  const sql = "SELECT home FROM contacts";
  const found = { python: python(sql, true), typescript: await typescript(sql, "{ home: number }"), go: go(sql, true) };
  assert.deepEqual(found, { python: ["narrow-type"], typescript: ["column-type-mismatch"], go: ["column-type-mismatch"] });
});

for (const [sql, rowType, expected] of QUERIES) {
  test(`Python, TypeScript and Go report the same rules on ${sql}`, async () => {
    const found = { python: python(sql, rowType), typescript: await typescript(sql, rowType), go: go(sql, rowType) };
    assert.deepEqual(found, { python: expected, typescript: expected, go: expected });
  });
}
