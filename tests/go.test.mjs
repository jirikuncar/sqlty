import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import { load as engine } from "../npm/wasm/engine.js";
import { load, queries, SOURCE } from "../docs/assets/playground/go.js";

const ask = await engine(await readFile(new URL("../npm/wasm/sqlty_wasm.wasm", import.meta.url)));
const wasm = await readFile(new URL("../docs/assets/playground/sqlty_go.wasm", import.meta.url));
const check = await load(new Response(wasm, { headers: { "content-type": "application/wasm" } }));
const schema = `CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, total NUMERIC(10, 2) NOT NULL);`;
const vet = (source, config = "") => check(source, (request) => ask({ ...request, schema, config }));

test("the example reports what go vet with sqlty-vet does, at its offsets", () => {
  const found = vet(SOURCE);
  const at = (text) => SOURCE.indexOf(text);
  assert.deepEqual(
    found.diagnostics.map(({ rule, severity, start }) => [rule, severity, start]),
    [
      ["nullable-mismatch", "error", at("`SELECT name, email")],
      ["unknown-column", "error", at("nme FROM")],
    ],
  );
  assert.deepEqual(
    found.queries.map((query) => [query.row_type, query.param_type, query.types]),
    [
      ["User", "func(name string)", ["int32", "string", "*string"]],
      ["contact", "sqlty.NoParams", ["string", "*string"]],
      ["string", "sqlty.NoParams", [""]],
      ["*float64", "func(userID int32)", ["pgtype.Numeric"]],
    ],
  );
});

test("a fix makes the field a pointer, or takes the column the engine suggests", () => {
  const found = vet(SOURCE);
  const at = (text) => SOURCE.indexOf(text);
  assert.deepEqual(
    found.diagnostics.map(({ fix }) => fix),
    [
      [{ start: at("string\n}\n\nvar contacts"), end: at("string\n}\n\nvar contacts"), replacement: "*" }],
      [{ start: at("nme FROM"), end: at(" FROM users`)\n\n// Ctrl"), replacement: "name" }],
    ],
  );
});

test("the severities of sqlty.toml apply to the analyzer's own rules", () => {
  const found = vet(SOURCE, '[rules]\nnullable-mismatch = "warn"\nunknown-column = "ignore"\n');
  assert.deepEqual(found.diagnostics.map(({ rule, severity }) => [rule, severity]), [["nullable-mismatch", "warn"]]);
});

test("what does not parse or compile is reported, and an unknown import too", () => {
  assert.deepEqual(vet("package q\nfunc {").diagnostics.map(({ rule, start }) => [rule, start]), [["syntax", 15]]);
  const found = vet('package q\n\nimport "os"\n\nvar é = os.Args\n');
  assert.deepEqual(found.diagnostics.map(({ rule }) => rule), ["compile"]);
  assert.match(found.diagnostics[0].message, /the playground has no package os/);
});

test("code that does not compile gets no sqlty checks, as go vet runs none", () => {
  const typo = vet(SOURCE.replace("GetUser, name)", "GetUser, nam)").replace("SELECT nme", "SELECT name"));
  assert.deepEqual(typo.diagnostics.map(({ rule }) => rule), ["compile"]);
  assert.match(typo.diagnostics[0].message, /undefined: nam/);
  assert.ok(vet(SOURCE).diagnostics.some(({ rule }) => rule === "unknown-column"));
});

test("completion and hover find a query by its text, in UTF-16 units", () => {
  const source = 'package q\n\nimport "github.com/jirikuncar/sqlty/go"\n\n// é\nvar Q = sqlty.SQL[string, sqlty.NoParams](`SELECT name FROM users`)\nvar R = sqlty.SQL[string, sqlty.NoParams]("SELECT \\x6e" + "ame FROM users")\n';
  const [query, ...rest] = queries(vet(source));
  assert.equal(rest.length, 0);
  const start = source.indexOf("SELECT name");
  assert.equal(query.sql, "SELECT name FROM users");
  assert.equal(query.at(start - 1), undefined);
  assert.equal(query.at(start + 7), 7);
  assert.deepEqual(query.range(7, 11), [start + 7, start + 11]);
  assert.deepEqual(queries({ error: "Loading" }), []);
});

test("sqlty.SQL written as a type is checked, not a crash", () => {
  const source = 'package q\n\nimport "github.com/jirikuncar/sqlty/go"\n\nvar Q sqlty.SQL[string, sqlty.NoParams] = "SELECT nme FROM users"\n';
  assert.deepEqual(vet(source).diagnostics.map(({ rule }) => rule), ["unknown-column"]);
});

test("each check reads sqlty.toml as it is now", () => {
  const ignore = '[rules]\nnullable-mismatch = "ignore"\n';
  const rules = (config) => vet(SOURCE, config).diagnostics.map(({ rule }) => rule);
  assert.deepEqual(rules(""), ["nullable-mismatch", "unknown-column"]);
  assert.deepEqual(rules(ignore), ["unknown-column"]);
  assert.deepEqual(rules(""), ["nullable-mismatch", "unknown-column"]);
  assert.deepEqual(rules("[rules"), ["internal-error"]);
  assert.deepEqual(rules(ignore), ["unknown-column"]);
  assert.deepEqual(rules("[rules"), ["internal-error"]);
});

test("a raw string with a carriage return has no text to complete in", () => {
  const source = 'package q\r\n\r\nimport "github.com/jirikuncar/sqlty/go"\r\n\r\nvar Q = sqlty.SQL[string, sqlty.NoParams](`SELECT\r\n name FROM users`)\r\n';
  assert.deepEqual(queries(vet(source)), []);
});
