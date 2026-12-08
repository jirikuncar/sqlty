const key = (name) => (/^[A-Za-z_$][\w$]*$/.test(name) ? name : JSON.stringify(name));

export const fields = {
  camel: (name) => name.replace(/_+([a-z0-9])/g, (_, c) => c.toUpperCase()),
  pascal: (name) => fields.camel(name).replace(/^./, (c) => c.toUpperCase()),
  snake: (name) => name.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase(),
  "screaming snake": (name) => fields.snake(name).toUpperCase(),
};

export const OPTIONS = {
  type: "object",
  properties: {
    schema: { anyOf: [{ type: "string" }, { type: "array", items: { type: "string" } }] },
    migrationsDir: { type: "string" },
    dialect: { type: "string" },
    version: { type: "string" },
    driver: { enum: ["pg", "postgres", "mysql2", "better-sqlite3"] },
    rules: { type: "object", additionalProperties: { enum: ["error", "warn", "ignore"] } },
    enforceType: { enum: ["fix", "suggest"] },
    overrides: {
      type: "object",
      properties: { types: { type: "object", additionalProperties: { type: "string" } } },
      additionalProperties: false,
    },
    targets: {
      type: "array",
      items: {
        type: "object",
        properties: {
          tag: { type: "string" },
          transform: { type: "string" },
          fieldTransform: { enum: Object.keys(fields) },
          skipTypeAnnotations: { type: "boolean" },
        },
        required: ["tag"],
        additionalProperties: false,
      },
    },
  },
  additionalProperties: false,
};

/**
 * What `check` takes from the options of the `sqlty/check-sql` rule, all but the schema, and
 * its `targets`, each with `matches(name)` for a tag name such as `db.query`.
 */
export function settingsOf(options) {
  const rules = Object.entries(options.rules ?? {}).map(([rule, severity]) => `${JSON.stringify(rule)} = ${JSON.stringify(severity)}`);
  const version = options.version ? `version = ${JSON.stringify(options.version)}\n` : "";
  return {
    dialect: options.dialect,
    config: version + (rules.length ? `[rules]\n${rules.join("\n")}\n` : ""),
    driver: options.driver,
    rules: options.rules,
    overrides: options.overrides?.types,
    targets: (options.targets ?? [{ tag: "sql" }]).map((target) => ({ ...target, matches: matcher(target.tag) })),
  };
}

function matcher(tag) {
  const regex = /^\/(.*)\/$/.exec(tag)?.[1];
  if (!regex) return (name) => name === tag;
  const compiled = new RegExp(`^(?:${regex})$`);
  return (name) => compiled.test(name);
}

const same = (name) => name;

/**
 * The row type of `columns`, each with its `typescript` type, as `target` (`transform`,
 * `fieldTransform`) writes it; `undefined` when two columns would share a key.
 */
export function rowType(columns, target) {
  const rename = fields[target.fieldTransform] ?? same;
  const keys = columns.map(({ name }) => key(rename(name)));
  if (new Set(keys).size < keys.length) return undefined;
  const members = columns.map(({ typescript }, i) => `${keys[i]}: ${typescript}`);
  const type = members.length ? `{ ${members.join("; ")} }` : "Record<string, never>";
  return target.transform ? target.transform.replaceAll("{type}", type) : type;
}

/** The first two of `columns` that `target`'s `fieldTransform` gives one key, as `[first, second, key]`. */
function sharedKey(columns, target) {
  const rename = fields[target.fieldTransform] ?? same;
  const seen = new Map();
  for (const { name } of columns) {
    const shared = key(rename(name));
    const first = seen.get(shared);
    if (first !== undefined && first !== name) return [first, name, shared];
    seen.set(shared, name);
  }
}

/**
 * The `param-type-mismatch` diagnostics of the `members` of `expressions` as `params` take
 * them, each with the `param` it is about: the driver throws, or the engine rejects what the
 * driver sends.
 */
function judged(expressions, params, request, settings) {
  const severity = settings.rules?.["param-type-mismatch"] ?? "error";
  if (severity === "ignore" || !expressions.some(({ members }) => members?.length)) return [];
  const thrown = [];
  const values = expressions.map(({ members = [] }, i) => {
    const each = members.map((member) => sent(member, params[i]?.sql_type, settings.driver)).filter(Boolean);
    const error = each.find((value) => value.error)?.error;
    if (error) thrown.push({ rule: "param-type-mismatch", message: `parameter ${i + 1} ${error}`, severity, param: i + 1, start: 0, end: 0, fix: [] });
    return error ? [] : each;
  });
  const answer = settings.engine({ ...request, values });
  return [...thrown, ...(answer.diagnostics ?? []).filter((found) => found.param !== undefined)];
}

const ESCAPE = /\\(u\{([\da-fA-F]+)\}|u([\da-fA-F]{4})|x([\da-fA-F]{2})|\r\n|[^])/y;
const SIMPLE = { n: "\n", t: "\t", r: "\r", b: "\b", f: "\f", v: "\v", 0: "\0" };

/** The value of a template's `raw` text, and the offset into `raw` of each of its UTF-16 units and of its end. */
export function cook(raw) {
  let text = "";
  const units = [];
  for (let i = 0; i < raw.length; ) {
    if (raw[i] !== "\\") {
      text += raw[i];
      units.push(i++);
      continue;
    }
    ESCAPE.lastIndex = i;
    const [escape, body, braced, four, two] = ESCAPE.exec(raw);
    const hex = braced ?? four ?? two;
    const value = hex ? String.fromCodePoint(parseInt(hex, 16)) : /^(\r\n|[\n\r\u2028\u2029])$/.test(body) ? "" : (SIMPLE[body] ?? body);
    text += value;
    for (let n = 0; n < value.length; n++) units.push(i);
    i += escape.length;
  }
  units.push(raw.length);
  return { text, units };
}

/**
 * The SQL of a template, its interpolations as `$1`, `$2`, ... (`?` in MySQL), and `range`,
 * the source range of a range of it. `quasis` are its texts as written, each with the source
 * offset of its start, or `pieces` of them where a fragment was spliced in, and `expressions`
 * the source ranges of its interpolations. A range in an interpolation's placeholder is all of
 * the interpolation. `at` is the offset into the SQL of a source offset in a text, `undefined`
 * elsewhere.
 */
export function compose(quasis, expressions, dialect = "postgres") {
  let sql = "";
  const segments = [];
  quasis.forEach((quasi, i) => {
    for (const { raw, start } of quasi.pieces ?? [quasi]) {
      const { text, units } = cook(raw);
      segments.push({ at: sql.length, length: text.length, start, units });
      sql += text;
    }
    const expression = expressions[i];
    if (expression) {
      const placeholder = dialect === "mysql" ? "?" : `$${i + 1}`;
      segments.push({ at: sql.length, length: placeholder.length, start: expression.start, end: expression.end });
      sql += placeholder;
    }
  });
  const offset = (at, isEnd) => {
    const inside = (s) => (isEnd ? s.at < at && at <= s.at + s.length : s.at <= at && at < s.at + s.length);
    const found = segments.find(inside) ?? segments.at(isEnd ? 0 : -1);
    if (found.end !== undefined) return isEnd ? found.end : found.start;
    return found.start + found.units[Math.min(Math.max(at - found.at, 0), found.length)];
  };
  const range = (start, end) => {
    const from = offset(start, false);
    return [from, Math.max(offset(end, true), from + 1)];
  };
  const at = (source) => {
    const found = segments.find((s) => s.units && s.start <= source && source <= s.start + s.units[s.length]);
    return found && found.at + found.units.findIndex((unit) => found.start + unit >= source);
  };
  return { sql, range, at };
}

const DATES = new Set(["DATE", "TIMESTAMP", "TIMESTAMPTZ"]);
const AT = "2024-01-02T03:04:05.000Z";

/**
 * What `driver` sends for the value `member` of a parameter of `sqlType`: `{ text }` as the
 * server reads it, `{ null: true }`, `{ error }` when the driver throws, `undefined` when it
 * is not judged (postgres.js 3.4 sends any value of a `boolean` parameter as `'t'` or `'f'`;
 * only `null` is judged for `mysql2` and `better-sqlite3`).
 * A member is `{ string }`, `{ number }`, `{ bigint }`, `{ boolean }`,
 * `{ date: true }`, `{ null: true }` or `{ undefined: true }`.
 */
export function sent(member, sqlType, driver = "postgres") {
  const type = (sqlType ?? "").replace(/\(.*\)$/, "").trim();
  const [kind, value] = Object.entries(member)[0];
  if (kind === "null" || (kind === "undefined" && driver === "pg")) return { null: true };
  if (driver !== "pg" && driver !== "postgres") return undefined;
  if (kind === "undefined") return { error: "is undefined, which postgres.js does not send" };
  if (driver === "postgres" && (type === "JSON" || type === "JSONB")) {
    if (kind === "bigint") return { error: `is ${value}n, which postgres.js cannot send as JSON` };
    return { text: kind === "date" ? JSON.stringify(AT) : JSON.stringify(value) };
  }
  if (driver === "postgres" && type === "BOOLEAN") return undefined;
  if (driver === "postgres" && DATES.has(type) && kind === "number") return Number.isNaN(new Date(value).getTime()) ? { error: `is ${value}, which postgres.js cannot read as a date` } : undefined;
  if (driver === "pg" && kind === "date") return { text: "2024-01-02T03:04:05.000+00:00" };
  return { text: kind === "date" ? AT : String(value) };
}

const DRIVERS = { mysql: "mysql2", sqlite: "better-sqlite3" };
const normalized = (text) => text.replace(/[\s;,]+/g, "").replace(/'([^'"\\]*)'/g, '"$1"');

/**
 * Check one template: `quasis` and `expressions` as `compose` takes them, `typeArguments` the
 * source range and `inner` text of its `<...>` if written (`inner` undefined when it cannot be
 * read, which leaves it unjudged), `tag` the source range of its tag.
 * `settings` has the engine, `schema` (`key` and `text()`), `dialect`, `config` (or `project`,
 * the `sqlty.toml` table the file reads, in its place), `driver`, `overrides` and `target`.
 *
 * The answer has `problems`: offsets into the source, each with its `fix` edits; the row type
 * one (`rule: "row-type"`) also says whether it is `missing`, and a row type written on a
 * statement that returns no rows is `row-type-without-rows`. `columns`, `params` and `type`
 * are what the engine read; `error` says why it could not.
 */
export function check({ quasis, expressions, typeArguments, tag }, settings) {
  const { engine, schema, target = {} } = settings;
  const dialect = settings.dialect ?? "postgres";
  const driver = settings.driver ?? DRIVERS[dialect.toLowerCase()] ?? "postgres";
  const { sql, range } = compose(quasis, expressions, dialect);
  const request = {
    op: "query",
    sql,
    schema_key: schema?.key,
    dialect,
    config: settings.config ?? "",
    typescript: { driver, types: settings.overrides },
    settings: settings.project,
  };
  let asked = request;
  let answer = engine(asked);
  if (answer.need === "schema") {
    const text = schema.text();
    asked = text.trim() ? { ...request, schema: text } : { ...request, schema_key: undefined };
    answer = engine(asked);
  }
  if (answer.error) return { sql, error: answer.error, problems: [] };
  const problems = [...answer.diagnostics, ...judged(expressions, answer.params, asked, { ...settings, driver })].map((found) => {
    const [start, end] = range(found.start, found.end);
    const fix = found.fix.map((edit) => {
      const [from, to] = range(edit.start, edit.end);
      return { start: from, end: to, replacement: edit.replacement };
    });
    const at = found.param === undefined ? { start, end } : expressions[found.param - 1];
    return { rule: found.rule, message: found.message, severity: found.severity, start: at.start, end: at.end, fix };
  });
  const result = { sql, columns: answer.columns, params: answer.params, problems };
  if (!answer.returns_rows && typeArguments) {
    const { severities } = engine({ op: "severities", dialect, config: request.config, settings: request.settings });
    const severity = severities?.["row-type-without-rows"] ?? "error";
    if (severity !== "ignore") {
      const { start, end } = typeArguments;
      problems.push({
        rule: "row-type-without-rows",
        message: "the statement returns no rows: remove the row type",
        severity,
        start,
        end,
        fix: [{ start, end, replacement: "" }],
      });
    }
  }
  if (!answer.returns_rows || !answer.columns || problems.length) return result;
  const type = rowType(answer.columns, target);
  result.type = type;
  const shared = !type && !target.skipTypeAnnotations && sharedKey(answer.columns, target);
  if (shared) {
    const [first, second, name] = shared;
    problems.push({
      rule: "row-type",
      message: `Columns \`${first}\` and \`${second}\` both become the key \`${name}\`: alias one`,
      severity: "error",
      missing: false,
      start: tag.start,
      end: tag.end,
      fix: [],
    });
  }
  if (!type || target.skipTypeAnnotations || (typeArguments && (typeArguments.inner === undefined || normalized(typeArguments.inner) === normalized(type))))
    return result;
  const [start, end] = typeArguments ? [typeArguments.start, typeArguments.end] : [tag.end, tag.end];
  problems.push({
    rule: "row-type",
    message: typeArguments ? `Row type does not match the query: expected ${type}` : `Query is missing its row type: ${type}`,
    severity: "error",
    missing: !typeArguments,
    start: typeArguments ? start : tag.start,
    end: typeArguments ? end : tag.end,
    fix: [{ start, end, replacement: `<${type}>` }],
  });
  return result;
}
