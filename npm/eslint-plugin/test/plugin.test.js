import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { ESLint } from "eslint";
import parser from "@typescript-eslint/parser";
import plugin from "@sqlty/eslint-plugin";
import metadata from "../package.json" with { type: "json" };

test("the plugin names itself as its package does", () => {
  assert.deepEqual(plugin.meta, { name: "@sqlty/eslint-plugin", version: metadata.version });
});

test("ESLint loads it from a flat config", async () => {
  const eslint = new ESLint({ overrideConfigFile: true, overrideConfig: { plugins: { sqlty: plugin } } });
  const [result] = await eslint.lintText("const x = 1;");
  assert.equal(result.errorCount, 0);
});

test("--fix settles on a row type that names an override type", async () => {
  const schema = fileURLToPath(new URL("./fixtures/schema.sql", import.meta.url));
  const eslint = new ESLint({
    overrideConfigFile: true,
    overrideConfig: {
      files: ["**/*.ts"],
      languageOptions: { parser },
      plugins: { sqlty: plugin },
      rules: { "sqlty/check-sql": ["error", { schema, overrides: { types: { JSON: "Doc[]" } } }] },
    },
    fix: true,
  });
  const query = "export const a = () => sql`SELECT to_json(pets) AS pet FROM pets`;";
  for (const declared of ["type Doc = { city: string };", "interface Doc { city: string }", 'import type { Doc } from "./doc";']) {
    const [result] = await eslint.lintText(`${declared}\n${query}`, { filePath: "queries.ts" });
    assert.deepEqual(result.messages, [], declared);
    assert.equal(result.output, `${declared}\nexport const a = () => sql<{ pet: Doc[] }>\`SELECT to_json(pets) AS pet FROM pets\`;`);
  }
});

test("sqlty.toml gives the schema and rules when the options do not", async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "sqlty-eslint-"));
  fs.mkdirSync(path.join(root, "db/migrations"), { recursive: true });
  fs.mkdirSync(path.join(root, "src"));
  fs.writeFileSync(path.join(root, "db/migrations/1.sql"), "-- +goose Up\nCREATE TABLE users (id INT PRIMARY KEY);\n-- +goose Down\nDROP TABLE users;");
  fs.writeFileSync(path.join(root, "db/migrations/2.sql"), "ALTER TABLE users ADD COLUMN name TEXT;");
  fs.writeFileSync(path.join(root, "db/extra.sql"), "CREATE TABLE pets (id INT PRIMARY KEY);");
  fs.writeFileSync(path.join(root, "sqlty.toml"), 'schema = ["db/migrations", "db/*.sql"]\n\n[rules]\nunknown-table = "ignore"\n');
  const lint = async (options) => {
    const eslint = new ESLint({
      cwd: root,
      overrideConfigFile: true,
      overrideConfig: { files: ["**/*.ts"], languageOptions: { parser }, plugins: { sqlty: plugin }, rules: { "sqlty/check-sql": ["error", options] } },
    });
    const source = "sql<{ name: string | null }>`SELECT name FROM users`; sql<{ nme: unknown }>`SELECT nme FROM pets`; sql<{ x: unknown }>`SELECT x FROM nowhere`;";
    const [result] = await eslint.lintText(source, { filePath: path.join(root, "src/queries.ts") });
    return result.messages.map(({ message }) => message);
  };
  assert.deepEqual(await lint({}), ["column `nme` does not exist in `pets` [unknown-column]"]);
  assert.deepEqual(await lint({ rules: { "unknown-column": "ignore", "unknown-table": "error" } }), ["table `nowhere` is not defined in the schema [unknown-table]"]);
  fs.writeFileSync(path.join(root, "sqlty.toml"), 'migrations = "db/migrations"\n');
  assert.deepEqual(await lint({}), ["table `pets` is not defined in the schema [unknown-table]", "table `nowhere` is not defined in the schema [unknown-table]"]);
});

test("a file reads the schema, dialect and rules of its database and overrides, under the ESLint options", async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "sqlty-eslint-"));
  fs.mkdirSync(path.join(root, "db"));
  fs.mkdirSync(path.join(root, "src/events"), { recursive: true });
  fs.writeFileSync(path.join(root, "db/a.sql"), "CREATE TABLE users (id INT PRIMARY KEY);");
  fs.writeFileSync(path.join(root, "db/b.sql"), "CREATE TABLE events (n INT NOT NULL);");
  const config = ['schema = "db/a.sql"', "", "[databases.events]", 'dialect = "mysql"', 'schema = "db/b.sql"', 'include = ["src/events"]', "", "[[overrides]]", 'include = ["src"]', 'rules = { unknown-table = "ignore" }'];
  fs.writeFileSync(path.join(root, "sqlty.toml"), config.join("\n"));
  const lint = async (file, options = {}) => {
    const eslint = new ESLint({
      cwd: root,
      overrideConfigFile: true,
      overrideConfig: { files: ["**/*.ts"], languageOptions: { parser }, plugins: { sqlty: plugin }, rules: { "sqlty/check-sql": ["error", options] } },
    });
    const source = "sql<{ n: number }>`SELECT n FROM events WHERE n = ${1}`; sql<{ x: unknown }>`SELECT x FROM nowhere`;";
    const [result] = await eslint.lintText(source, { filePath: path.join(root, file) });
    return result.messages.map(({ message }) => message);
  };
  assert.deepEqual(await lint("src/events/q.ts"), []);
  assert.deepEqual(await lint("src/q.ts", { rules: { "unknown-table": "error" } }), [
    "table `events` is not defined in the schema [unknown-table]",
    "table `nowhere` is not defined in the schema [unknown-table]",
  ]);
  fs.writeFileSync(path.join(root, "sqlty.toml"), 'schema = ["db/a.sql", "db/gone.sql"]');
  await assert.rejects(lint("src/q.ts"), /Schema file not found: .*gone\.sql/);
});

test("the version option, or the sqlty.toml one, reports what the oldest server lacks", async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "sqlty-eslint-"));
  fs.writeFileSync(path.join(root, "schema.sql"), "CREATE TABLE users (name TEXT NOT NULL);");
  const lint = async (options, config) => {
    if (config) fs.writeFileSync(path.join(root, "sqlty.toml"), config);
    const eslint = new ESLint({
      cwd: root,
      overrideConfigFile: true,
      overrideConfig: { files: ["**/*.ts"], languageOptions: { parser }, plugins: { sqlty: plugin }, rules: { "sqlty/check-sql": ["error", options] } },
    });
    const [result] = await eslint.lintText("sql<{ n: number }>`SELECT regexp_count(name, 'a') AS n FROM users`;", { filePath: path.join(root, "q.ts") });
    return result.messages.map(({ message }) => message);
  };
  const schema = path.join(root, "schema.sql");
  assert.deepEqual(await lint({ schema, version: ">=14" }), ["function `regexp_count` needs PostgreSQL 15; this database allows >=14 [unknown-function]"]);
  assert.deepEqual(await lint({ schema }), []);
  const toml = 'schema = "schema.sql"\nversion = ">=14"\n';
  assert.deepEqual(await lint({}, toml), ["function `regexp_count` needs PostgreSQL 15; this database allows >=14 [unknown-function]"]);
  assert.deepEqual(await lint({ version: ">=15" }, toml), []);
});

test("the driver follows the dialect, and one of another dialect is a configuration error", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "sqlty-eslint-"));
  const schema = path.join(dir, "schema.sql");
  fs.writeFileSync(schema, "CREATE TABLE person (big BIGINT NOT NULL, active BOOLEAN NOT NULL, born DATETIME NOT NULL);");
  const lint = async (options) => {
    const eslint = new ESLint({
      cwd: dir,
      overrideConfigFile: true,
      overrideConfig: { files: ["**/*.ts"], languageOptions: { parser }, plugins: { sqlty: plugin }, rules: { "sqlty/check-sql": ["error", { schema, ...options }] } },
    });
    const [result] = await eslint.lintText("sql`SELECT big, active, born FROM person`;", { filePath: path.join(dir, "q.ts") });
    return result.messages.map(({ message }) => message);
  };
  assert.deepEqual(await lint({ dialect: "mysql" }), ["Query is missing its row type: { big: number; active: number; born: Date } [stale-rewrite]"]);
  assert.deepEqual(await lint({ dialect: "sqlite", driver: "better-sqlite3" }), ["Query is missing its row type: { big: number; active: number; born: string } [stale-rewrite]"]);
  await assert.rejects(lint({ dialect: "mysql", driver: "postgres" }), /sqlty: driver "postgres" does not fit dialect "mysql"; use "mysql2"/);
  await assert.rejects(lint({ dialect: "postgres", driver: "slonik" }), /sqlty: driver "slonik" is not one of: better-sqlite3, mysql2, pg, postgres/);
});
