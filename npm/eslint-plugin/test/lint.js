import { dirname } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import { Linter, RuleTester } from "eslint";
import parser from "@typescript-eslint/parser";
import plugin from "../index.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

export const schema = fileURLToPath(new URL("./fixtures/schema.sql", import.meta.url));
export const file = fileURLToPath(new URL("./fixtures/file.ts", import.meta.url));
export const rule = plugin.rules["check-sql"];

const syntax = { parser };
const typeInformation = { parser, parserOptions: { project: "tsconfig.json", tsconfigRootDir: dirname(schema), disallowAutomaticSingleRunInference: true } };

export const tester = new RuleTester({ languageOptions: syntax });
export const typed = new RuleTester({ languageOptions: typeInformation });

const linted = (languageOptions) => (code, options) =>
  new Linter().verify(code, { files: ["**/*.ts"], languageOptions, plugins: { sqlty: plugin }, rules: { "sqlty/check-sql": ["error", options] } }, file);

export const lint = linted(syntax);
export const lintTyped = linted(typeInformation);
