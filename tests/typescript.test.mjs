import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { test } from "node:test";

import { load } from "../npm/wasm/engine.js";
import { compose, cook, jsonType, rowType } from "../docs/assets/playground/core.js";
import { drivers, eslintOptions, lint as linted, queries as held, settingsOf, tsType } from "../docs/assets/playground/typescript.js";

globalThis.self = globalThis;
await import("../docs/assets/playground/templates.js");
const Worker = self.customTSWorkerFactory(class {}, { typescript: createRequire(import.meta.url)("../npm/node_modules/typescript") });
const templates = (source) => new Worker().templates(source);
const lint = async (source, settings) => linted(source, await templates(source), settings);
const queries = async (source, dialect, targets) => held(await templates(source), dialect, targets);

const engine = await load(await readFile(new URL("../npm/wasm/sqlty_wasm.wasm", import.meta.url)));
const text = `CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT NOT NULL, email TEXT, scores NUMERIC[]);
CREATE TYPE mood AS ENUM ('ok');
CREATE TABLE moods (id INT PRIMARY KEY, moods mood[] NOT NULL, spent INTERVAL);`;
const schema = { key: "test", text: () => text };
const settings = (more = {}) => ({ engine, schema, targets: settingsOf({}).targets, ...more });
const targets = (...list) => settingsOf({ targets: list }).targets;

test("tagged templates are read from the TypeScript syntax tree, outside comments and strings", async () => {
  const source = [
    "// sql`SELECT 1` in a comment",
    "/* sql`SELECT 2` */ const s = 'sql`SELECT 3`' + \"\\\"sql`\";",
    "other`SELECT 4`; `SELECT 5`; (x>`6`); f()`7`;",
    "this.db.sql`SELECT 8`;",
    "sql<{ a: Map<string, number> }>`SELECT ${f({ a: '}' })} ${`n${1}`} 9`;",
    "(sql)`${(sql)`a`} ${db.sql(x)} ${db?.sql(x)} ${(sql as any)`b`}`;",
    "/* unterminated",
  ].join("\n");
  const found = await templates(source);
  assert.deepEqual(found.map(({ name }) => name), ["other", "this.db.sql", "sql", "sql", "sql"]);
  const typed = found[2];
  assert.deepEqual(typed.typeArguments, { start: source.indexOf("<{"), end: source.indexOf("`SELECT ${f"), inner: "{ a: Map<string, number> }" });
  assert.deepEqual(typed.quasis.map(({ raw }) => raw), ["SELECT ", " ", " 9"]);
  assert.deepEqual(
    typed.expressions.map(({ start, end, tag }) => [source.slice(start, end), tag]),
    [["f({ a: '}' })", "f"], ["`n${1}`", undefined]],
  );
  assert.deepEqual(found[3].expressions.map(({ tag }) => tag), ["sql", "db.sql", undefined, undefined]);
  assert.equal(source.slice(found[3].tag.start, found[3].tag.end), "(sql)");
  assert.deepEqual(await templates("x > y`z`"), [{ name: "y", tag: { start: 4, end: 5 }, typeArguments: undefined, quasis: [{ raw: "z", start: 6 }], expressions: [] }]);
  assert.deepEqual((await templates("sql`SELECT ${unclosed"))[0].expressions, [{ start: 13, end: 21, tag: undefined }]);
});

test("a template holding a query fragment is left to the fragment", async () => {
  const source = "sql`SELECT * FROM ${sql`users`} WHERE nme = 1`; sql`SELECT ${(sql(x))} FROM users WHERE nme = 1`; f`${sql`SELECT nme FROM users`}`";
  const found = await lint(source, settings());
  assert.deepEqual(found.queries.map(({ sql }) => sql), ["users", "SELECT nme FROM users"]);
  assert.deepEqual(found.diagnostics.map(({ rule, start }) => [rule, source.slice(start, start + 3)]), [["unparsed-query", "use"], ["unknown-column", "nme"]]);
});

test("a missing and a stale row type, an unknown column and its fix, on their lines", async () => {
  const source = [
    "const a = sql`SELECT id, name FROM users WHERE id = ${id}`;",
    "const b = sql<{ id: number }>`SELECT id FROM users`;",
    "const c = sql<{ name: string }>`SELECT name FROM users`;",
    "const d = sql`SELECT nme FROM users`;",
    "const e = sql`SELECT * FROM ${sql(table)}`;",
    "const f = sql`DELETE FROM users WHERE id = ${id}`;",
  ].join("\n");
  const found = await lint(source, settings());
  assert.deepEqual(
    found.diagnostics.map(({ rule, line, missing }) => [rule, line, missing]),
    [["row-type", 1, true], ["row-type", 2, false], ["unknown-column", 4, undefined]],
  );
  assert.equal(found.diagnostics[0].fix[0].replacement, "<{ id: string; name: string }>");
  assert.equal(found.diagnostics[2].fix[0].replacement, "name");
  assert.deepEqual(found.queries.map(({ line }) => line), [1, 2, 3, 4, 6]);
  assert.equal(found.queries[0].params[0].sql_type, "BIGINT");
});

test("a table.column override types its column through an alias", async () => {
  const overrides = { BIGINT: "bigint", "users.id": "UserId" };
  const found = await lint("sql`SELECT u.id AS key, id FROM users u`", settings(settingsOf({ overrides: { types: overrides } })));
  assert.equal(found.queries[0].type, "{ key: UserId; id: UserId }");
});

test("the values a host reads in interpolations are judged as the driver sends them", async () => {
  const source = "sql`SELECT id FROM users WHERE id = ${a} AND name = ${b} AND to_json(name)::jsonb = ${c}`";
  const [template] = await templates(source);
  const members = [[{ string: "forty" }, { number: 4.5 }], [{ undefined: true }], [{ bigint: "5" }, { date: true }]];
  template.expressions.forEach((expression, i) => (expression.members = members[i]));
  const messages = (more) => linted(source, [template], settings({ targets: targets({ tag: "sql", skipTypeAnnotations: true }), ...more })).diagnostics.map(({ message }) => message);
  assert.deepEqual(messages(), [
    "parameter 2 is undefined, which postgres.js does not send",
    "parameter 3 is 5n, which postgres.js cannot send as JSON",
    "parameter 1 is 'forty', which is not valid input for bigint",
  ]);
  assert.deepEqual(messages({ driver: "pg" }), [
    "parameter 1 is 'forty', which is not valid input for bigint",
    "parameter 3 is '2024-01-02T03:04:05.000+00:00', which is not valid JSON",
  ]);
  assert.deepEqual(messages({ rules: { "param-type-mismatch": "ignore" } }), []);
  const { sent } = await import("../docs/assets/playground/core.js");
  assert.deepEqual(sent({ boolean: true }, "BOOLEAN"), undefined);
  assert.deepEqual(sent({ number: 1e300 }, "DATE"), { error: "is 1e+300, which postgres.js cannot read as a date" });
  assert.deepEqual(sent({ number: 0 }, "TIMESTAMP(3)"), undefined);
  assert.deepEqual(sent({ date: true }, "TEXT", "pg"), { text: "2024-01-02T03:04:05.000+00:00" });
  assert.deepEqual(sent({ date: true }, "JSON"), { text: '"2024-01-02T03:04:05.000Z"' });
});

test("skipTypeAnnotations reports the SQL only, and an engine error stops the check", async () => {
  const source = "sql`SELECT id FROM users`";
  assert.deepEqual((await lint(source, settings({ targets: targets({ tag: "sql", skipTypeAnnotations: true }) }))).diagnostics, []);
  assert.match((await lint(source, settings({ dialect: "nope" }))).error, /nope/);
});

test("columns that fieldTransform gives one key are reported without a row type", async () => {
  const source = 'sql`SELECT name, name AS "Name" FROM users`';
  const found = await lint(source, settings({ targets: targets({ tag: "sql", fieldTransform: "pascal" }) }));
  assert.deepEqual(
    found.diagnostics.map(({ rule, message }) => [rule, message]),
    [["row-type", "Columns `name` and `Name` both become the key `Name`: alias one"]],
  );
});

test("the schema is sent again once the engine no longer holds its key", async () => {
  let sent = 0;
  const counting = { key: "fresh", text: () => (sent++, text) };
  await lint("sql`SELECT id FROM users`", settings({ schema: counting }));
  await lint("sql`SELECT id FROM users`", settings({ schema: counting }));
  assert.equal(sent, 1);
});

test("escapes, interpolations and line continuations map back to the source", () => {
  assert.deepEqual(cook(String.raw`a\n\x41\u0042\u{1F600}\`\
b`), { text: "a\nAB\u{1F600}`b", units: [0, 1, 3, 7, 13, 13, 22, 26, 27] });
  const { sql, range, at } = compose([{ raw: "SELECT ", start: 10 }, { raw: " AS x", start: 30 }], [{ start: 19, end: 28 }]);
  assert.equal(sql, "SELECT $1 AS x");
  assert.deepEqual(range(7, 9), [19, 28]);
  assert.deepEqual(range(10, 12), [31, 33]);
  assert.deepEqual(range(0, 0), [10, 11]);
  assert.deepEqual([5, 10, 17, 19, 30, 35, 36].map(at), [undefined, 0, 7, undefined, 9, 14, undefined]);
  assert.equal(compose([{ raw: String.raw`a\nb`, start: 0 }], []).at(3), 2);
});

test("completion in a template reads its query and maps the replaced word back", async () => {
  const source = "const a = 1;\nconst b = sql`SELECT na FROM users WHERE id = ${a}`;";
  const cursor = source.indexOf(" FROM");
  const [query] = await queries(source, "postgres", settingsOf({}).targets);
  assert.deepEqual([query.sql, query.at(cursor)], ["SELECT na FROM users WHERE id = $1", 9]);
  const found = engine({ op: "complete", sql: query.sql, offset: query.at(cursor), schema: text });
  assert.equal(found.items[0].label, "name");
  assert.deepEqual(query.range(found.start, found.end), [cursor - 2, cursor]);
  assert.equal(query.at(source.indexOf("${a}") + 2), undefined);
  assert.equal(query.at(3), undefined);
  const [empty] = await queries("sql``", "postgres", settingsOf({}).targets);
  assert.equal(engine({ op: "complete", sql: empty.sql, offset: empty.at(4), schema: text }).items[0].label, "SELECT … FROM …");
});

test("row types follow the driver, the overrides, transform and fieldTransform", () => {
  const columns = [
    { name: "user_id", sql_type: "BIGINT", nullable: false },
    { name: "total", sql_type: "DECIMAL(10, 2)", nullable: true },
    { name: "two words", sql_type: null, nullable: null },
  ];
  assert.equal(
    rowType(columns, { transform: "{type}[]", fieldTransform: "camel" }, drivers.postgres),
    '{ userId: string; total: string | null; "two words": unknown }[]',
  );
  assert.equal(rowType(columns.slice(0, 1), { fieldTransform: "pascal" }, drivers.pg, { BIGINT: "bigint" }), "{ UserId: bigint }");
  assert.equal(rowType([{ name: "userId", sql_type: "INT" }], { fieldTransform: "screaming snake" }, drivers.pg), "{ USER_ID: number }");
  assert.equal(rowType([], {}, drivers.pg), "Record<string, never>");
});

test("arrays differ by driver", () => {
  const cases = [
    ["ARRAY<DECIMAL>", "number[]", "string[]"],
    ["ARRAY<MOOD>", "string", "string[]"],
    ["ARRAY<ARRAY<INT>>", "number[][]", "number[][]"],
    ["INTERVAL", 'import("postgres-interval").IPostgresInterval', "string"],
    ["ARRAY<INTERVAL>", 'import("postgres-interval").IPostgresInterval[]', "string[]"],
  ];
  for (const [sqlType, pg, postgres] of cases) {
    assert.equal(tsType(sqlType, drivers.pg), pg, sqlType);
    assert.equal(tsType(sqlType, drivers.postgres), postgres, sqlType);
  }
  assert.equal(tsType("ARRAY<UUID>", drivers.pg, { UUID: "Id | string" }), "(Id | string)[]");
});

test("a string Literal of the engine is a union of its values", () => {
  const pet = "typing.Literal['dog', 'cat']";
  const cases = [
    ["PET", pet, "'dog' | 'cat'", "'dog' | 'cat'"],
    ["ARRAY<PET>", `list[${pet}]`, "string", "('dog' | 'cat')[]"],
    ["ARRAY<TEXT>", `list[${pet}]`, "('dog' | 'cat')[]", "('dog' | 'cat')[]"],
    ["ARRAY<ARRAY<PET>>", `list[list[${pet}]]`, "string[]", "('dog' | 'cat')[][]"],
    ["INT", "typing.Literal[1]", "number", "number"],
    ["TEXT", "typing.Literal[\"it's\"]", "string", "string"],
    ["TEXT", "typing.Literal['a\\'b']", "string", "string"],
    ["TEXT", "str", "string", "string"],
  ];
  for (const [sqlType, pythonType, pg, postgres] of cases) {
    assert.equal(tsType(sqlType, drivers.pg, {}, pythonType), pg, sqlType);
    assert.equal(tsType(sqlType, drivers.postgres, {}, pythonType), postgres, sqlType);
  }
});

test("a JSON shape of the engine is its TypeScript type", () => {
  const value = (shape, nullable = false) => ({ shape, nullable });
  const shape = {
    object: [
      { name: "id", value: value("number"), optional: false },
      { name: "two words", value: value({ array: value("string", true) }, true), optional: true },
      { name: "extra", value: value({ map: value("any", true) }), optional: false },
      { name: "none", value: value("null", true), optional: false },
      { name: "flag", value: value("boolean"), optional: false },
    ],
  };
  assert.equal(
    jsonType(shape),
    '{ id: number; "two words"?: (string | null)[] | null; extra: Record<string, unknown>; none: null; flag: boolean }',
  );
  assert.equal(jsonType({ object: [] }), "Record<string, never>");
  const columns = [{ name: "doc", sql_type: "JSONB", nullable: true, json: { array: value("number") } }];
  assert.equal(rowType(columns, {}, drivers.pg), "{ doc: number[] | null }");
  assert.equal(rowType(columns, {}, drivers.pg, { JSONB: "Doc" }), "{ doc: Doc | null }");
});

test("each target checks the templates of its tag, a /regex/ too", async () => {
  const source = "db.query`SELECT nme FROM users`; sql`SELECT nme FROM users`; other`SELECT nme FROM users`";
  const found = await lint(source, settings({ targets: targets({ tag: "/db\\.\\w+/" }, { tag: "sql", skipTypeAnnotations: true }) }));
  assert.deepEqual(found.diagnostics.map(({ rule, start }) => [rule, start]), [["unknown-column", 16], ["unknown-column", 44]]);
});

test("eslint.config.js gives the literal options of sqlty/check-sql, never running the file", () => {
  const config = `import sqlty from "@sqlty/eslint-plugin";
export default [{
  plugins: { sqlty },
  rules: {
    // postgres.js by default
    'sqlty/check-sql': ["error", { driver: 'pg', targets: [{ tag: "/db\\\\.query/", }], rules: { "unknown-column": "warn" }, migrationsDir: 'it\\'s "q" \\x41\\u{42}\\u0043\\n' }],
  },
}];`;
  assert.deepEqual(eslintOptions(config).options, {
    driver: "pg",
    targets: [{ tag: "/db\\.query/" }],
    rules: { "unknown-column": "warn" },
    migrationsDir: 'it\'s "q" ABC\n',
  });
  assert.deepEqual(eslintOptions('"sqlty/check-sql": [2, { targets: [{ tag: "sql", skipTypeAnnotations: false }] }]').options.targets, [{ tag: "sql", skipTypeAnnotations: false }]);
  assert.equal(eslintOptions('"sqlty/check-sql": [.5, -1.5]').error, "eslint.config.js: the options of sqlty/check-sql is an object");
  assert.deepEqual(eslintOptions("  "), { options: {} });
  const commented = '// "sqlty/check-sql": was off\n/* "sqlty/check-sql": "off" */ const s = "//"; "sqlty/check-sql": ["warn", { driver: "pg" }]';
  assert.deepEqual(eslintOptions(commented), { options: { driver: "pg" } });
  assert.deepEqual(eslintOptions('"sqlty/check-sql": "off"'), { options: null });
  assert.deepEqual(eslintOptions('"sqlty/check-sql": 1'), { options: {} });
  const errors = [
    ["rules: {}", "eslint.config.js does not configure sqlty/check-sql"],
    ['"sqlty/check-sql": ["error", { driver: pg }]', "only literal values are read, not pg at offset 41"],
    ['"sqlty/check-sql": ["error", { a: 1 /* c */ b: 2 }]', "expected , at offset 44"],
    ['"sqlty/check-sql": ["error", { "a', "unterminated string at offset 31"],
    ['"sqlty/check-sql": ["error", { 1: 2 }]', "expected a key at offset 31"],
    ['"sqlty/check-sql": ["error", { a: 1 // no end', "expected , at offset 45"],
    ['"sqlty/check-sql": ', "only literal values are read, not the end at offset 19"],
    ['"sqlty/check-sql": ["error", "sql"]', "the options of sqlty/check-sql is an object"],
    ['"sqlty/check-sql": ["error", { driver: "p" }]', "driver is one of pg, postgres"],
    ['"sqlty/check-sql": ["error", { driver: "constructor" }]', "driver is one of pg, postgres"],
    ['"sqlty/check-sql": ["error", { targets: "sql" }]', "targets is an array"],
    ['"sqlty/check-sql": ["error", { targets: [{ tag: 1 }] }]', "targets[0].tag is a string"],
    ['"sqlty/check-sql": ["error", { targets: [{ tag: "sql", transform: 1 }] }]', "targets[0].transform is a string"],
    ['"sqlty/check-sql": ["error", { targets: [{ tag: "sql", fieldTransform: "nope" }] }]', "targets[0].fieldTransform is one of camel, pascal, snake, screaming snake"],
    ['"sqlty/check-sql": ["error", { targets: [{}] }]', "targets[0] has tag"],
    ['"sqlty/check-sql": ["error", { overrides: { types: 1 } }]', "overrides.types is an object"],
    ['"sqlty/check-sql": ["error", { schema: ["a", 1] }]', "schema[1] is a string"],
    ['"sqlty/check-sql": ["error", { schema: 1 }]', "schema is string or array"],
    ['"sqlty/check-sql": ["error", { n: 1 }]', "the options of sqlty/check-sql has no n"],
    ['"sqlty/check-sql": ["error", { targets: [{ tag: "/(/" }] }]', "Invalid regular expression: /^(?:()$/: Unterminated group"],
    ['"sqlty/check-sql": ["error", { targets: [{ tag: "/(a+)+b/" }] }]', "a regex tag repeats no group"],
    ['"sqlty/check-sql": ["error", { targets: [{ tag: "/(?:x|y){2}/" }] }]', "a regex tag repeats no group"],
  ];
  for (const [config, message] of errors) assert.equal(eslintOptions(config).error.replace("eslint.config.js: ", ""), message, config);
  assert.equal(settingsOf({ rules: { "unknown-column": "warn" } }).config, '[rules]\n"unknown-column" = "warn"\n');
});
