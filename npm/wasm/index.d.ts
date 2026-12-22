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
  /** The URI of the source in Language Server Protocol answers; `untitled:source` by default. */
  uri?: string;
};

export type AnalyzeRequest = Source & { op: "analyze" };
export type FormatRequest = Source & { op: "format" };
/**
 * `offset` counts UTF-16 code units, as JavaScript strings do. With `sql`, a host that finds
 * the query itself sends it bare: `offset` and the answer's positions are into `sql`.
 */
type Cursor = (Source | (Omit<Source, "source"> & { sql: string })) & { offset: number };
export type CompleteRequest = Cursor & { op: "complete" };
export type HoverRequest = Cursor & { op: "hover" };
export type SignatureRequest = Cursor & { op: "signature" };
/** Each of `schema_files` is the URI of a file read into `schema` and the UTF-16 offset it starts at; `untitled:schema.sql` by default. */
export type DefinitionRequest = Cursor & { op: "definition"; schema_files?: [string, number][] };
export type TokensRequest = Source & { op: "tokens" };
/** Turns `diagnostics` that `analyze`, `query` or a host reported into Language Server Protocol ones of `source`. */
export type DiagnosticsRequest = Pick<Source, "source" | "uri"> & {
  op: "diagnostics";
  diagnostics: (Omit<Diagnostic, "line"> & { related?: Related[] })[];
};
export type LegendRequest = { op: "legend" };
/** The diagnostics `source` gets against `schema` but not against `before`, as `sqlty breaking` reports. */
export type BreakingRequest = Source & { op: "breaking"; before: string };
/**
 * Types one bare SQL query, for a host in any language: `schema` once with a `schema_key`,
 * then the key alone until the answer is `{ need: "schema" }`. A cached key keeps its schema,
 * so a new schema text needs a new key. With `typescript`, each column and parameter gets
 * the TypeScript type `driver` (the dialect's by default) gives its value, `types` (by
 * `table.column` or SQL type) first. A `driver` of another dialect is an `error`.
 */
export type QueryRequest = Omit<Source, "source" | "schema"> & {
  op: "query";
  /** The schema, or the text of each of its files in order. */
  schema?: string | string[];
  sql: string;
  schema_key?: string;
  typescript?: { driver?: "pg" | "postgres" | "mysql2" | "better-sqlite3"; types?: Record<string, string> };
  /** Per placeholder, what a host may send for it: the text the server reads, or `null`. */
  values?: ({ text: string } | { null: true })[][];
  /** The language whose types `unknown-type` names: `typescript` when `typescript` is set, else `python`. */
  language?: "python" | "typescript" | "go";
};
/** The severity of each rule by name, as `config` or `settings` set them, for a host that checks a language itself. */
export type SeveritiesRequest = Omit<Source, "source" | "schema"> & { op: "severities" };

export type SuppressRequest = Omit<Source, "source" | "schema"> & {
  op: "suppress";
  comments: [number, string][];
  found: [number, string][];
};
/** Validates the sqlty table of the file `path` holding `source`. */
export type ConfigRequest = { op: "config"; source: string; path: string; required?: boolean };
/**
 * Finds the configuration of the directory `path` as `sqlty check` does, reading `files` (`null`: no such file);
 * with `file`, the table that file reads, its database and overrides applied.
 */
export type ProjectRequest = {
  op: "project";
  path: string;
  files: Record<string, string | null>;
  file?: string;
};
/**
 * Expands the `schema` `entries` of a table, relative to the directory `path`, as `sqlty check` does,
 * listing directories from `listings` (each entry `[name, isDirectory]`; `null`: no such directory).
 */
export type SchemaRequest = {
  op: "schema";
  path: string;
  entries: string[];
  listings: Record<string, [string, boolean][] | null>;
};
export type Request =
  | AnalyzeRequest
  | FormatRequest
  | CompleteRequest
  | HoverRequest
  | SignatureRequest
  | DefinitionRequest
  | TokensRequest
  | DiagnosticsRequest
  | LegendRequest
  | BreakingRequest
  | QueryRequest
  | SeveritiesRequest
  | SuppressRequest
  | ConfigRequest
  | ProjectRequest
  | SchemaRequest;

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
  /** Other places it is about. */
  related?: Related[];
};

export type Related = { start: number; end: number; message: string };

export type Rule = { id: string; reference: string; docs: string | null; reasoning: string };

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
  | { strings: string[] }
  | { integers: number[] }
  | { array: JsonValue }
  | { map: JsonValue }
  | { object: { name: string; value: JsonValue; optional: boolean }[] };
export type JsonValue = { shape: JsonShape; nullable: boolean };

/** What `query` answers: `columns` is `null` when unknown, as for SQL that does not parse; offsets count UTF-16 code units of `sql`; `dialect` is the canonical name of the dialect the query is read in. */
export type QueryAnswer = {
  returns_rows: boolean;
  columns: { name: string; sql_type: string | null; nullable: boolean | null; json: JsonShape | null; type?: string | null }[] | null;
  params: { index: number; name: string | null; sql_type: string | null; nullable: boolean | null; type?: string | null }[];
  /** A `param-type-mismatch` names the placeholder of the value as `param`. */
  diagnostics: (Omit<Diagnostic, "line"> & { param?: number })[];
  dialect: string;
};

export type { CompletionList, Hover, SignatureHelp, Location, SemanticTokens, SemanticTokensLegend, LspDiagnostic, CodeAction } from "./lsp.js";
import type { CompletionList, Hover, SignatureHelp, Location, SemanticTokens, SemanticTokensLegend, LspDiagnostic, CodeAction } from "./lsp.js";

export type ProjectAnswer =
  | { config: Settings; file: string }
  | { need: string }
  | { warning: string }
  | null;

export type SchemaAnswer = { files: string[] } | { need: string };

export type Answer =
  | Analysis
  | { formatted: string }
  | CompletionList
  | Hover
  | SignatureHelp
  | Location
  | SemanticTokens
  | SemanticTokensLegend
  | { diagnostics: LspDiagnostic[]; actions: (CodeAction | null)[] }
  | { diagnostics: Diagnostic[] }
  | QueryAnswer
  | { severities: Record<string, "error" | "warn" | "ignore"> }
  | { kept: number[]; unused: { comment: number; message: string }[] }
  | { need: "schema" }
  | { config: Settings }
  | ProjectAnswer
  | SchemaAnswer
  | null;

/** Answers a request synchronously. */
export interface Engine {
  (request: AnalyzeRequest): Analysis | Failure;
  (request: FormatRequest): { formatted: string } | Failure;
  (request: CompleteRequest): CompletionList | null | Failure;
  (request: HoverRequest): Hover | null | Failure;
  (request: SignatureRequest): SignatureHelp | null | Failure;
  (request: DefinitionRequest): Location | null | Failure;
  (request: TokensRequest): SemanticTokens | Failure;
  (request: DiagnosticsRequest): { diagnostics: LspDiagnostic[]; actions: (CodeAction | null)[] } | Failure;
  (request: LegendRequest): SemanticTokensLegend;
  (request: BreakingRequest): { diagnostics: Diagnostic[] } | Failure;
  (request: QueryRequest): QueryAnswer | { need: "schema" } | Failure;
  (request: SeveritiesRequest): { severities: Record<string, "error" | "warn" | "ignore"> } | Failure;
  (request: SuppressRequest): { kept: number[]; unused: { comment: number; message: string }[] } | Failure;
  (request: ConfigRequest): { config: Settings } | null | Failure;
  (request: ProjectRequest): ProjectAnswer | Failure;
  (request: SchemaRequest): SchemaAnswer;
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
