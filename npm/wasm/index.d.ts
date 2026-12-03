/** A sqlty table, as `sqlty.toml` or `[tool.sqlty]` holds it. */
export type Settings = Record<string, unknown>;

type Source = {
  /** The Python module, read as Python 3.14. */
  source: string;
  /** `CREATE TABLE` statements the queries are typed against. */
  schema?: string;
  /** `postgres` (default), `mysql`, `sqlite`, or another sqlparser-rs dialect. */
  dialect?: string;
  /** The text of a `sqlty.toml`: `dialect`, `driver`, `import-style`, `param-types`, `preview`, `max-query-variants`, `rules`, `types`, `deprecated-columns` and `tenancy` apply. */
  config?: string;
  /** A table `config` or `project` answered, in place of `config`. */
  settings?: Settings;
  /** With `file`, the directory `settings` came from: routes `file` to its database and overrides. */
  base?: string;
  file?: string;
};

export type AnalyzeRequest = Source & { op: "analyze" };
export type FormatRequest = Source & { op: "format" };
/**
 * `offset` counts UTF-16 code units, as JavaScript strings do. With `sql`, a host that finds
 * the query itself sends it bare: `offset` and the answer's offsets are into `sql`.
 */
type Cursor = (Source | (Omit<Source, "source"> & { sql: string })) & { offset: number };
export type CompleteRequest = Cursor & { op: "complete" };
export type HoverRequest = Cursor & { op: "hover" };
export type SignatureRequest = Cursor & { op: "signature" };
/** The diagnostics `source` gets against `schema` but not against `before`, as `sqlty breaking` reports. */
export type BreakingRequest = Source & { op: "breaking"; before: string };
/**
 * Types one bare SQL query, for a host in any language: `schema` once with a `schema_key`,
 * then the key alone until the answer is `{ need: "schema" }`. A cached key keeps its schema,
 * so a new schema text needs a new key.
 */
export type QueryRequest = Omit<Source, "source"> & {
  op: "query";
  sql: string;
  schema_key?: string;
  /** Per placeholder, what a host may send for it: the text the server reads, or `null`. */
  values?: ({ text: string } | { null: true })[][];
};
/** The severity of each rule by name, as `config` or `settings` set them, for a host that checks a language itself. */
export type SeveritiesRequest = Omit<Source, "source" | "schema"> & { op: "severities" };
/** Validates the sqlty table of the file `path` holding `source`. */
export type ConfigRequest = { op: "config"; source: string; path: string; required?: boolean };
/** Finds the configuration of the directory `path` as `sqlty check` does, reading `files` (`null`: no such file). */
export type ProjectRequest = {
  op: "project";
  path: string;
  files: Record<string, string | null>;
};
export type Request =
  | AnalyzeRequest
  | FormatRequest
  | CompleteRequest
  | HoverRequest
  | SignatureRequest
  | BreakingRequest
  | QueryRequest
  | SeveritiesRequest
  | ConfigRequest
  | ProjectRequest;

export type Failure = { error: string };

/** A replacement of `start` to `end`; offsets count UTF-16 code units. */
export type Edit = { start: number; end: number; replacement: string };

export type Diagnostic = {
  rule: string;
  message: string;
  severity: "error" | "warn";
  line: number;
  start: number;
  end: number;
  /** The edits of its quick fix, if any. */
  fix: Edit[];
};

export type Rule = { id: string; reference: string; reasoning: string };

export type Query = {
  line: number;
  sql: string;
  /** Such as `tuple[int, str]`; `null` when unknown. */
  row_type: string | null;
  columns: {
    name: string;
    type: string | null;
    sql_type: string | null;
    type_rule: Rule | null;
    nullability_rule: Rule | null;
  }[];
  params: {
    index: number;
    name: string | null;
    type: string;
    sql_type: string | null;
    nullable: boolean | null;
  }[];
};

export type Analysis = {
  diagnostics: Diagnostic[];
  queries: Query[];
  /**
   * SQL tokens to color: start, end, the LSP semantic token type (`keyword`, `function`,
   * `string`, `number`, `comment`, `operator`, `parameter`, `class` for a table, `interface`
   * for a view, `namespace` for a schema, `variable` for an alias or CTE, `property` for a
   * column, `type`) and its modifiers (`declaration`, `defaultLibrary`, `deprecated`).
   */
  highlights: [number, number, string, string[]][];
  /** What `sqlty rewrite`, `sqlty strip` and `sqlty check --fix` make of the source. */
  rewritten: string;
  stripped: string;
  fixed: string;
};

/** The shape of the JSON a query builds, such as `json_build_object('id', id)`: `any` when unknown. */
export type JsonShape =
  | "any"
  | "null"
  | "boolean"
  | "number"
  | "string"
  | { array: JsonValue }
  | { map: JsonValue }
  | { object: { name: string; value: JsonValue; optional: boolean }[] };
export type JsonValue = { shape: JsonShape; nullable: boolean };

/** What `query` answers: `columns` is `null` when unknown, as for SQL that does not parse; offsets count UTF-16 code units of `sql`. */
export type QueryAnswer = {
  returns_rows: boolean;
  columns: { name: string; sql_type: string | null; python_type: string | null; nullable: boolean | null; json: JsonShape | null }[] | null;
  params: { index: number; name: string | null; sql_type: string | null; nullable: boolean | null }[];
  /** A `param-type-mismatch` names the placeholder of the value as `param`. */
  diagnostics: (Omit<Diagnostic, "line"> & { param?: number })[];
};

export type Completions = {
  start: number;
  end: number;
  items: {
    label: string;
    kind: "table" | "view" | "cte" | "column" | "join" | "function" | "keyword" | "result" | "value";
    detail: string;
    sql_type: string | null;
    nullable: boolean | null;
  }[];
};

/** Markdown about the word at `offset`. */
export type Hover = { start: number; end: number; contents: string };

/** The overloads of the built-in function whose arguments hold `offset`. */
export type Signatures = {
  /** Each `parameters` entry is the `[start, end]` of a parameter in `label`. */
  signatures: { label: string; url: string; parameters: [number, number][] }[];
  active_signature: number;
  /** Past the last parameter, the count of parameters, which Monaco and VS Code highlight none for. */
  active_parameter: number;
};

export type ProjectAnswer =
  | { config: Settings; file: string }
  | { need: string }
  | { warning: string }
  | null;

export type Answer =
  | Analysis
  | { formatted: string }
  | Completions
  | Hover
  | Signatures
  | { diagnostics: Diagnostic[] }
  | QueryAnswer
  | { severities: Record<string, "error" | "warn" | "ignore"> }
  | { need: "schema" }
  | { config: Settings }
  | ProjectAnswer
  | null;

/** Answers a request synchronously. */
export interface Engine {
  (request: AnalyzeRequest): Analysis | Failure;
  (request: FormatRequest): { formatted: string } | Failure;
  (request: CompleteRequest): Completions | null | Failure;
  (request: HoverRequest): Hover | null | Failure;
  (request: SignatureRequest): Signatures | null | Failure;
  (request: BreakingRequest): { diagnostics: Diagnostic[] } | Failure;
  (request: QueryRequest): QueryAnswer | { need: "schema" } | Failure;
  (request: SeveritiesRequest): { severities: Record<string, "error" | "warn" | "ignore"> } | Failure;
  (request: ConfigRequest): { config: Settings } | null | Failure;
  (request: ProjectRequest): ProjectAnswer | Failure;
  (request: Request): Answer | Failure;
}

/**
 * Starts the engine from `sqlty_wasm.wasm`: its bytes, a `Response`, or a URL to fetch (or
 * read, for a `file:` URL in Node.js; a relative one resolves against the page). By default,
 * the module next to this file.
 */
export function load(
  wasm?: BufferSource | Response | URL | string | Promise<BufferSource | Response | URL | string>,
): Promise<Engine>;
