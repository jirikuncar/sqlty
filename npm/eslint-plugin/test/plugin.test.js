import assert from "node:assert/strict";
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
