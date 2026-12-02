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
  fs.writeFileSync(path.join(root, "db/migrations/1.sql"), "CREATE TABLE users (id INT PRIMARY KEY);");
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
});
