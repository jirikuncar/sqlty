// TypeScript in the playground: the checks of @sqlty/eslint-plugin (core.js, copied from
// npm/eslint-plugin by `make playground`) on the tagged templates of the source, with the
// options of eslint.config.js. ESLint reads templates from a TypeScript syntax tree; this
// reads them with a scanner that skips comments and strings, enough for the examples a
// playground holds.
import { check, compose, drivers, settingsOf, tsType } from "./core.js";

export { drivers, settingsOf, tsType };

const IDENTIFIER = /[\w$.]/;

/** The tagged templates of `source` whose tag name `matches`, as `check` takes them. */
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

/** The template starting at the backtick at `i`: its texts, interpolations and end. */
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

/** The offset of the `}` that closes the interpolation from `i`. */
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

/** The tag of the template at `i` and its `<...>`, when it has one. */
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

/**
 * What the plugin reports on `source`, as the playground lists diagnostics, and each query
 * it checked: `settings` as `check` takes them, with the `targets` of `settingsOf`.
 */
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

/** The query of each template of `targets` in `source`: its `sql`, and `at` and `range` mapping offsets, as `compose` gives them. */
export function queries(source, dialect, targets) {
  const matches = (name) => targets.some((target) => target.matches(name));
  return templates(source, matches).map(({ quasis, expressions }) => compose(quasis, expressions, dialect));
}

/**
 * The options of the `sqlty/check-sql` rule in `config`, an eslint.config.js, read without
 * running it and checked as the rule's schema checks them: `{ options }`, `{ options: null }`
 * when the rule is off, or `{ error }`. A blank config gives the default options.
 */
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

/** Throws what the rule's schema would say of `options`, the regex of a tag included. */
function checked(options) {
  if (typeof options !== "object" || Array.isArray(options)) throw new Error("the options of sqlty/check-sql are an object");
  if (options.driver !== undefined && !Object.hasOwn(drivers, options.driver)) {
    throw new Error(`driver is one of ${Object.keys(drivers).join(", ")}`);
  }
  const { targets } = options;
  if (targets !== undefined && !(Array.isArray(targets) && targets.every((target) => typeof target?.tag === "string"))) {
    throw new Error("targets is a list of { tag }");
  }
  settingsOf(options);
}

/** `text` with its comments blanked, offsets kept. */
function uncommented(text) {
  return text.replace(/(["'`])(?:\\.|(?!\1)[^\\])*\1|\/\/[^\n]*|\/\*[^]*?(?:\*\/|$)/g, (found) =>
    found.startsWith("/") ? found.replace(/[^\n]/g, " ") : found,
  );
}

const NAME = /[A-Za-z_$][\w$]*/y;
const NUMBER = /-?\d+(\.\d+)?/y;

/** A reader of the JavaScript literal at `i` of `text`: strings, numbers, arrays and objects. */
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
    const body = found[0].slice(1, -1);
    return JSON.parse(`"${quote === '"' ? body : body.replace(/\\'|"/g, (c) => (c === '"' ? '\\"' : "'"))}"`);
  };
  return { value };
}
