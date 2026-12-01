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

/** The TypeScript type `driver` gives a value of `sqlType`, `overrides` (by SQL type) first; a `string` the engine's `pythonType` holds as `typing.Literal[...]` is the union of its values. */
export function tsType(sqlType, driver, overrides = {}, pythonType = null) {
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
