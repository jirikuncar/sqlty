import { check } from "../assets/playground/core.js";
import { SCHEMA, SLOT } from "./levels.js";

export function source(level, values) {
  let index = 0;
  return level.code.replaceAll(SLOT, () => values[index++]);
}

export function judge(level, values, sqlty, vet) {
  const text = source(level, values);
  if (level.language === "python") return sqlty({ op: "analyze", source: text, schema: SCHEMA, dialect: "postgres" }).diagnostics;
  if (level.language === "go") return vet(text, (asked) => sqlty({ op: "query", schema: SCHEMA, dialect: "postgres", source: "", ...asked })).diagnostics;
  const [, type, sql] = /sql<([\s\S]*?)\[\]>`([\s\S]*?)`/.exec(text);
  return check(
    { quasis: [{ raw: sql, start: 0 }], expressions: [], typeArguments: { inner: `${type}[]`, start: 0, end: 0 }, tag: { start: 0, end: 0 } },
    { engine: sqlty, schema: { key: "typing-game", text: () => SCHEMA }, driver: "postgres", target: { tag: "sql", transform: "{type}[]" } },
  ).problems;
}
