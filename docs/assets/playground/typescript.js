import { check, compose, drivers, OPTIONS, settingsOf, tsType } from "./core.js";

export { drivers, settingsOf, tsType };

const IDENTIFIER = /[\w$.]/;

export function templates(source, matches = (name) => name === "sql") {
  const found = [];
  let i = 0;
  while (i < source.length) {
    const c = source[i];
    if (c === "/" && (source[i + 1] === "/" || source[i + 1] === "*")) {
      const close = source[i + 1] === "/" ? "\n" : "*/";
      const at = source.indexOf(close, i + 2);
      i = at < 0 ? source.length : at + close.length;
    }
    else if (c === '"' || c === "'") i = string(source, i);
    else if (c === "`") {
      const template = read(source, i);
      const tagged = tagOf(source, i);
      if (tagged && matches(tagged.name)) found.push({ ...template, ...tagged });
      i = template.end;
    } else i++;
  }
  return found;
}

function string(source, i) {
  const quote = source[i++];
  while (i < source.length && source[i] !== quote && source[i] !== "\n") i += source[i] === "\\" ? 2 : 1;
  return i + 1;
}

function read(source, i) {
  const quasis = [];
  const expressions = [];
  let start = i + 1;
  for (i = start; i < source.length; i++) {
    if (source[i] === "\\") i++;
    else if (source[i] === "`") break;
    else if (source[i] === "$" && source[i + 1] === "{") {
      quasis.push({ raw: source.slice(start, i), start });
      const from = i + 2;
      i = closing(source, from);
      expressions.push({ start: from, end: i });
      start = i + 1;
    }
  }
  quasis.push({ raw: source.slice(start, i), start });
  return { quasis, expressions, end: i + 1 };
}

function closing(source, i) {
  for (let depth = 0; i < source.length; i++) {
    const c = source[i];
    if (c === '"' || c === "'") i = string(source, i) - 1;
    else if (c === "`") i = read(source, i).end - 1;
    else if (c === "{") depth++;
    else if (c === "}" && depth-- === 0) return i;
  }
  return i;
}

function tagOf(source, i) {
  let end = i;
  let typeArguments;
  if (source[end - 1] === ">") {
    let depth = 0;
    let at = end - 1;
    for (; at >= 0; at--) {
      if (source[at] === ">") depth++;
      else if (source[at] === "<" && --depth === 0) break;
    }
    if (at < 0) return undefined;
    typeArguments = { start: at, end, inner: source.slice(at + 1, end - 1) };
    end = at;
  }
  let start = end;
  while (start > 0 && IDENTIFIER.test(source[start - 1])) start--;
  if (start === end) return undefined;
  return { name: source.slice(start, end), tag: { start, end }, typeArguments };
}

export function lint(source, settings) {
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
  for (const template of templates(source, (name) => targets.some((target) => target.matches(name)))) {
    if (template.expressions.some(({ start, end }) => /\bsql\s*[`(<]/.test(source.slice(start, end)))) continue;
    const found = check(template, { ...rest, target: targets.find((target) => target.matches(template.name)) });
    if (found.error) return { error: found.error, diagnostics: [], queries: [] };
    diagnostics.push(...found.problems.map((problem) => ({ ...problem, line: line(problem.start) })));
    queries.push({ line: line(template.tag.start), sql: found.sql, type: found.type, columns: found.columns ?? [], params: found.params ?? [] });
  }
  return { diagnostics, queries };
}

export function queries(source, dialect, targets) {
  const matches = (name) => targets.some((target) => target.matches(name));
  return templates(source, matches).map(({ quasis, expressions }) => compose(quasis, expressions, dialect));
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
  const type = Array.isArray(value) ? "array" : value === null ? "null" : typeof value;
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
