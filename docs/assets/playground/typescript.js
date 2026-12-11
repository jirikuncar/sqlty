import { check, OPTIONS, settingsOf } from "./core.js";

export { settingsOf };

export function lint(source, found, settings) {
  const diagnostics = [];
  const queries = [];
  const starts = [0];
  for (let at = source.indexOf("\n"); at >= 0; at = source.indexOf("\n", at + 1)) starts.push(at + 1);
  const line = (offset) => {
    let [low, high] = [0, starts.length - 1];
    while (low < high) {
      const middle = (low + high + 1) >> 1;
      if (starts[middle] <= offset) low = middle;
      else high = middle - 1;
    }
    return low + 1;
  };
  const { targets, ...rest } = settings;
  for (const template of found) {
    const target = targetOf(targets, template.name);
    if (!target || template.expressions.some(({ tag }) => targetOf(targets, tag))) continue;
    const checked = check(template, { ...rest, target });
    if (checked.error) return { error: checked.error, diagnostics: [], queries: [] };
    diagnostics.push(...checked.problems.map((problem) => ({ ...problem, line: line(problem.start) })));
    queries.push({ line: line(template.tag.start), sql: checked.sql, type: checked.type, columns: checked.columns ?? [], params: checked.params ?? [] });
  }
  return { diagnostics, queries };
}

export function queries(found, dialect, targets, engine) {
  return found
    .filter(({ name }) => targetOf(targets, name))
    .map(({ quasis, expressions }) => {
      const composed = (asked) => engine({ op: "compose", dialect, template: { quasis, expressions }, ...asked });
      return {
        sql: composed({}).sql,
        at: (offset) => composed({ at: offset }).at ?? undefined,
        range: (start, end) => composed({ ranges: [[start, end]] }).ranges[0],
      };
    });
}

function targetOf(targets, name) {
  return name && targets.find((target) => target.matches(name));
}

export function eslintOptions(config) {
  if (!config.trim()) return { options: {} };
  const rule = /(["'])sqlty\/check-sql\1\s*:\s*/g;
  const code = uncommented(config);
  const found = rule.exec(code);
  if (!found) return { error: "eslint.config.js does not configure sqlty/check-sql" };
  try {
    const value = literal(config, found.index + found[0].length).value();
    const [severity, options = {}] = Array.isArray(value) ? value : [value];
    if (severity === "off" || severity === 0) return { options: null };
    checked(options);
    return { options };
  } catch (error) {
    return { error: `eslint.config.js: ${error.message}` };
  }
}

function checked(options) {
  fits(options, OPTIONS, "");
  if (options.targets?.some(({ tag }) => /^\/.*(?<!\\)\)[*+{].*\/$/.test(tag))) throw new Error("a regex tag repeats no group");
  settingsOf(options);
}

function fits(value, schema, at) {
  const name = at || "the options of sqlty/check-sql";
  const type = (value === null && "null") || (Array.isArray(value) && "array") || typeof value;
  if (schema.anyOf) {
    const branch = schema.anyOf.find((each) => each.type === type);
    if (!branch) throw new Error(`${name} is ${schema.anyOf.map((each) => each.type).join(" or ")}`);
    return fits(value, branch, at);
  }
  if (schema.enum && !schema.enum.includes(value)) throw new Error(`${name} is one of ${schema.enum.join(", ")}`);
  if (schema.type && schema.type !== type) throw new Error(`${name} is ${/^[aeiou]/.test(schema.type) ? "an" : "a"} ${schema.type}`);
  if (type === "array") value.forEach((item, i) => fits(item, schema.items, `${at}[${i}]`));
  if (type !== "object") return;
  for (const key of schema.required ?? []) if (!Object.hasOwn(value, key)) throw new Error(`${name} has ${key}`);
  for (const [key, item] of Object.entries(value)) {
    const property = schema.properties && Object.hasOwn(schema.properties, key) ? schema.properties[key] : schema.additionalProperties;
    if (!property) throw new Error(`${name} has no ${key}`);
    fits(item, property, at ? `${at}.${key}` : key);
  }
}

function uncommented(text) {
  return text.replace(/(["'`])(?:\\.|(?!\1)[^\\])*\1|\/\/[^\n]*|\/\*[^]*?(?:\*\/|$)/g, (found) =>
    found.startsWith("/") ? found.replace(/[^\n]/g, " ") : found,
  );
}

const NAME = /[A-Za-z_$][\w$]*/y;
const ESCAPES = { n: "\n", t: "\t", r: "\r", b: "\b", f: "\f", v: "\v", 0: "\0" };
const NUMBER = /-?(\d+\.?\d*|\.\d+)/y;

function literal(text, i) {
  const skip = () => {
    for (;;) {
      while (/\s/.test(text[i] ?? "")) i++;
      if (text.startsWith("//", i)) i = text.indexOf("\n", i) < 0 ? text.length : text.indexOf("\n", i);
      else if (text.startsWith("/*", i)) i = text.indexOf("*/", i) < 0 ? text.length : text.indexOf("*/", i) + 2;
      else return text[i];
    }
  };
  const at = (pattern) => {
    pattern.lastIndex = i;
    const found = pattern.exec(text);
    if (found) i = pattern.lastIndex;
    return found?.[0];
  };
  const expect = (c) => {
    if (skip() !== c) throw new Error(`expected ${c} at offset ${i}`);
    i++;
  };
  const items = (close, item) => {
    while (skip() !== close) {
      item();
      if (skip() !== close) expect(",");
    }
    i++;
  };
  const value = () => {
    const c = skip();
    if (c === "[") {
      i++;
      const list = [];
      items("]", () => list.push(value()));
      return list;
    }
    if (c === "{") {
      i++;
      const object = {};
      items("}", () => {
        const key = skip() === '"' || text[i] === "'" ? string() : at(NAME);
        if (!key) throw new Error(`expected a key at offset ${i}`);
        expect(":");
        object[key] = value();
      });
      return object;
    }
    if (c === '"' || c === "'") return string();
    const number = at(NUMBER);
    if (number) return Number(number);
    const name = at(NAME);
    if (name === "true" || name === "false") return name === "true";
    throw new Error(`only literal values are read, not ${name ?? c ?? "the end"} at offset ${i}`);
  };
  const string = () => {
    const quote = text[i];
    const end = quote === '"' ? /"(?:\\.|[^"\\\n])*"/y : /'(?:\\.|[^'\\\n])*'/y;
    end.lastIndex = i;
    const found = end.exec(text);
    if (!found) throw new Error(`unterminated string at offset ${i}`);
    i = end.lastIndex;
    return found[0].slice(1, -1).replace(/\\(?:x([\da-fA-F]{2})|u\{([\da-fA-F]+)\}|u([\da-fA-F]{4})|([^]))/g, (_, x, braced, u, c) =>
      c === undefined ? String.fromCodePoint(parseInt(x ?? braced ?? u, 16)) : (ESCAPES[c] ?? c),
    );
  };
  return { value };
}
