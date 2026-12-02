const INTERVAL = 'import("postgres-interval").IPostgresInterval';

const pg = {
  scalars: {
    SMALLINT: "number",
    INT: "number",
    INTEGER: "number",
    SERIAL: "number",
    SMALLSERIAL: "number",
    OID: "number",
    REAL: "number",
    FLOAT: "number",
    DOUBLE: "number",
    BOOLEAN: "boolean",
    BOOL: "boolean",
    DATE: "Date",
    TIMESTAMP: "Date",
    TIMESTAMPTZ: "Date",
    INTERVAL,
    BYTEA: "Buffer",
    VARBINARY: "Buffer",
    JSON: "unknown",
    JSONB: "unknown",
  },
  arrays: {
    BOOLEAN: "boolean",
    BOOL: "boolean",
    BYTEA: "Buffer",
    VARBINARY: "Buffer",
    SMALLINT: "number",
    INT: "number",
    INTEGER: "number",
    OID: "number",
    BIGINT: "string",
    REAL: "number",
    FLOAT: "number",
    DOUBLE: "number",
    NUMERIC: "number",
    DECIMAL: "number",
    CHAR: "string",
    BPCHAR: "string",
    VARCHAR: "string",
    TEXT: "string",
    MACADDR: "string",
    INET: "string",
    CIDR: "string",
    UUID: "string",
    MONEY: "string",
    TIME: "string",
    TIMETZ: "string",
    NUMRANGE: "string",
    DATE: "Date",
    TIMESTAMP: "Date",
    TIMESTAMPTZ: "Date",
    INTERVAL,
    JSON: "unknown",
    JSONB: "unknown",
  },
};

const scalars = {
  SMALLINT: "number",
  INT: "number",
  INTEGER: "number",
  SERIAL: "number",
  SMALLSERIAL: "number",
  OID: "number",
  REAL: "number",
  FLOAT: "number",
  DOUBLE: "number",
  BOOLEAN: "boolean",
  BOOL: "boolean",
  DATE: "Date",
  TIMESTAMP: "Date",
  TIMESTAMPTZ: "Date",
  BYTEA: "Buffer",
  VARBINARY: "Buffer",
  JSON: "unknown",
  JSONB: "unknown",
};
const postgres = { scalars, arrays: scalars, everyArray: true };

export const drivers = { pg, postgres };

/** The `table.column` keys of `overrides`; the engine types the column of the `i`th as the Python type `sqlty_column_<i>`. */
export const columnOverrides = (overrides = {}) => Object.keys(overrides).filter((name) => name.includes("."));

/**
 * The TypeScript type `driver` gives a value of `sqlType`, `overrides` (by `table.column`, then
 * by SQL type) first; a `string` the engine's `pythonType` holds as `typing.Literal[...]` is the
 * union of its values.
 */
export function tsType(sqlType, driver, overrides = {}, pythonType = null) {
  const column = /^sqlty_column_(\d+)$/.exec(pythonType ?? "")?.[1];
  if (column !== undefined) return overrides[columnOverrides(overrides)[column]];
  if (sqlType == null) return "unknown";
  const name = sqlType.replace(/\(.*\)$/, "").trim();
  if (name in overrides) return overrides[name];
  const element = /^ARRAY<(.*)>$/.exec(name)?.[1];
  if (element === undefined) return narrowed(driver.scalars[name] ?? "string", pythonType);
  const inner = element.replace(/\(.*\)$/, "").trim();
  const item = /^list\[(.*)\]$/.exec(pythonType ?? "")?.[1];
  if (/^ARRAY</.test(inner)) return `${tsType(inner, driver, overrides, item)}[]`;
  if (inner in overrides) return `${wrap(overrides[inner])}[]`;
  if (inner in driver.arrays) return `${wrap(narrowed(driver.arrays[inner], item))}[]`;
  return driver.everyArray ? `${wrap(narrowed("string", item))}[]` : "string";
}

/** The TypeScript type of a JSON `shape` the engine answers for a column, such as `{ id: number }`. */
export function jsonType(shape) {
  if (typeof shape === "string") return { any: "unknown", null: "null" }[shape] ?? shape;
  if (shape.array) return `${wrap(jsonValue(shape.array))}[]`;
  if (shape.map) return `Record<string, ${jsonValue(shape.map)}>`;
  const fields = shape.object.map(({ name, value, optional }) => `${key(name)}${optional ? "?" : ""}: ${jsonValue(value)}`);
  return fields.length ? `{ ${fields.join("; ")} }` : "Record<string, never>";
}

const jsonValue = ({ shape, nullable }) => (nullable && shape !== "null" && shape !== "any" ? `${jsonType(shape)} | null` : jsonType(shape));

export const key = (name) => (/^[A-Za-z_$][\w$]*$/.test(name) ? name : JSON.stringify(name));

const LITERAL = /^typing\.Literal\[(.*)\]$/;
const VALUE = /^\s*'([^'\\]*)'\s*(?:,|$)/;

function narrowed(type, pythonType) {
  let rest = LITERAL.exec(pythonType ?? "")?.[1];
  if (type !== "string" || rest === undefined) return type;
  const values = [];
  while (rest) {
    const value = VALUE.exec(rest);
    if (!value) return type;
    values.push(`'${value[1]}'`);
    rest = rest.slice(value[0].length);
  }
  return values.join(" | ");
}

const wrap = (type) => (/[|&]/.test(type) ? `(${type})` : type);
