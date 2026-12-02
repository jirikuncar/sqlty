import { load } from "./engine.js";
import { released, versions } from "./release.js";
import { decode, encode, MAX_LINK } from "./share.js";
import { fold, unfold } from "./steps.js";
import { SOURCE as GO, load as loadGo, queries as goQueries } from "./go.js";
import { drivers, eslintOptions, lint, queries, settingsOf, tsType } from "./typescript.js";

const MONACO = new URL("../vendor/monaco/vs", import.meta.url).href;
const LEGEND = [
  "keyword",
  "string",
  "number",
  "comment",
  "operator",
  "parameter",
  "function",
  "class",
  "interface",
  "namespace",
  "variable",
  "property",
  "type",
  "enumMember",
];
const MODIFIERS = ["declaration", "defaultLibrary", "deprecated"];

const SCHEMA = `CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT
);

CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id),
    total NUMERIC(10, 2) NOT NULL,
    placed_at TIMESTAMP NOT NULL
);
`;

const SOURCE = `from sqlty import SQL

# sqlty rewrite wraps a query in SQL[T], its row type; sqlty check keeps T up to date.
users = SQL[tuple[int, str, str | None]]("--sql\\nSELECT id, name, email FROM users WHERE name = %s")

# A string that starts with --sql is a query. Parameters are typed by what they are
# compared with: "Types" shows them.
totals = """--sql
SELECT u.name, SUM(o.total) AS spent, MAX(o.placed_at) AS last_order
FROM users AS u
LEFT JOIN orders AS o ON o.user_id = u.id
WHERE o.placed_at > %(since)s
GROUP BY u.name"""

# A typo in a column name.
typo = "--sql\\nSELECT nme FROM users"

# A row type that does not match the query.
stale = SQL[tuple[int, str]]("--sql\\nSELECT id, email FROM users")

# In a query, Ctrl+Space completes tables and columns, and hovering a name shows its type.
joined = "--sql\\nSELECT o.id, u.name FROM orders AS o JOIN users AS u ON u.id = o.user_id"
`;

const TYPESCRIPT = `import postgres from "postgres";

// @sqlty/eslint-plugin checks the sql tagged templates of TypeScript in ESLint, with no
// database: "Fix all" writes each row type, as eslint --fix does.
const sql = postgres();

export const user = (id: number) => sql\`SELECT id, name, email FROM users WHERE id = \${id}\`;

// The drivers differ: numeric is a string in both, numeric[] is number[] in node-postgres:
// set the driver of eslint.config.js to pg.
export const totals = (since: Date) => sql<{ name: string; spent: number }[]>\`
  SELECT u.name, SUM(o.total) AS spent, MAX(o.placed_at) AS last_order
  FROM users AS u
  LEFT JOIN orders AS o ON o.user_id = u.id
  WHERE o.placed_at > \${since}
  GROUP BY u.name
\`;

// An enum is the union of its values, and JSON built in the query has its shape.
export const statuses = sql\`
  SELECT s.id, s.status, json_build_object('total', o.total, 'placed_at', o.placed_at) AS order_info
  FROM shipments AS s
  JOIN orders AS o ON o.id = s.order_id
\`;

// A typo in a column name.
export const typo = sql\`SELECT nme FROM users\`;
`;

const TYPESCRIPT_SCHEMA = `${SCHEMA}
CREATE TYPE shipment_status AS ENUM ('packed', 'shipped', 'delivered');

CREATE TABLE shipments (
    id INTEGER PRIMARY KEY,
    order_id INTEGER NOT NULL REFERENCES orders (id),
    status shipment_status NOT NULL
);
`;

const DRIVER_TYPES = `declare module "postgres" {
  type Row = Record<string, any>;
  interface PendingQuery<T> extends Promise<T> {}
  interface Sql {
    <T extends readonly unknown[] = Row[]>(strings: TemplateStringsArray, ...values: unknown[]): PendingQuery<T>;
    end(): Promise<void>;
  }
  function postgres(url?: string, options?: object): Sql;
  export default postgres;
}

declare module "pg" {
  interface QueryResult<R> { rows: R[]; rowCount: number | null }
  class Queryable {
    constructor(config?: string | object);
    connect(): Promise<void>;
    query<R = Record<string, any>>(text: string, values?: unknown[]): Promise<QueryResult<R>>;
    end(): Promise<void>;
  }
  export class Client extends Queryable {}
  export class Pool extends Queryable {}
  const pg: { Client: typeof Client; Pool: typeof Pool };
  export default pg;
}
`;

const ESLINT_CONFIG = `import parser from "@typescript-eslint/parser";
import sqlty from "@sqlty/eslint-plugin";

export default [
  {
    files: ["**/*.ts"],
    languageOptions: { parser },
    plugins: { sqlty },
    rules: {
      "sqlty/check-sql": ["error", {
        schema: "schema.sql",
        driver: "postgres",
        targets: [{ tag: "sql", transform: "{type}[]" }],
      }],
    },
  },
];
`;

const CONFIG = `# The [tool.sqlty] keys that need no files: dialect, import-style and rules.
[rules]
stale-rewrite = "error"
`;

const RELEASE = new URLSearchParams(location.search).get("version");
let fellBack = "";

let typed = false;
const [monaco, ask, examples] = await Promise.all([
  loadMonaco(),
  engine(),
  fetch(new URL("examples.json", import.meta.url)).then((response) => response.json()),
]);
monaco.typescript.typescriptDefaults.setModeConfiguration({});
monaco.typescript.typescriptDefaults.setWorkerOptions({ customWorkerPath: new URL("templates.js", import.meta.url).href });
monaco.typescript.typescriptDefaults.addExtraLib(DRIVER_TYPES, "file:///node_modules/drivers.d.ts");

for (const [name, base] of [["sqlty-light", "vs"], ["sqlty-dark", "vs-dark"]]) {
  monaco.editor.defineTheme(name, {
    base,
    inherit: true,
    rules: [
      { token: "keyword", foreground: base === "vs" ? "0000ff" : "569cd6" },
      { token: "number", foreground: base === "vs" ? "098658" : "b5cea8" },
      { token: "comment", foreground: base === "vs" ? "008000" : "6a9955" },
      { token: "operator", foreground: base === "vs" ? "000000" : "d4d4d4" },
      { token: "parameter", foreground: base === "vs" ? "001080" : "9cdcfe" },
      { token: "function", foreground: base === "vs" ? "795e26" : "dcdcaa" },
      ...["class", "interface", "namespace", "type"].map((token) => ({
        token,
        foreground: base === "vs" ? "267f99" : "4ec9b0",
      })),
      ...["variable", "property"].map((token) => ({
        token,
        foreground: base === "vs" ? "001080" : "9cdcfe",
      })),
      { token: "property.deprecated", fontStyle: "strikethrough" },
      { token: "enumMember", foreground: base === "vs" ? "0070c1" : "4fc1ff" },
      { token: "string", foreground: base === "vs" ? "a31515" : "ce9178" },
    ],
    colors: {},
  });
}
const theme = () => (document.body.dataset.mdColorScheme === "slate" ? "sqlty-dark" : "sqlty-light");
new MutationObserver(() => monaco.editor.setTheme(theme())).observe(document.body, {
  attributes: true,
  attributeFilter: ["data-md-color-scheme"],
});

examples.unshift({ name: "Tour", source: SOURCE, schema: SCHEMA, dialect: "postgres", config: CONFIG });
examples.push({ name: "TypeScript (ESLint plugin)", language: "typescript", source: TYPESCRIPT, schema: TYPESCRIPT_SCHEMA, dialect: "postgres", config: ESLINT_CONFIG });
examples.push({ name: "Go (go vet)", language: "go", source: GO, schema: SCHEMA, dialect: "postgres", config: "" });
examples.push({ name: "Tour in steps", deck: new URL("steps.json", import.meta.url) }, { name: "Open a file...", file: true });

let mounted;
function mount() {
  const root = document.getElementById("sqlty-playground");
  if (root === mounted?.root) return;
  mounted?.abort();
  mounted = root && Object.assign(new AbortController(), { root });
  if (root) start(root, mounted.signal);
}
mount();
window.document$?.subscribe(mount);

async function start(root, signal) {
  const [shared, linkedDeck] = await Promise.all([
    decode(location.hash.slice(1)),
    fetchDeck(new URLSearchParams(location.search).get("steps")).catch((error) => ({ error })),
  ]);
  if (signal.aborted) return;
  const disposables = [];
  const owned = (disposable) => (disposables.push(disposable), disposable);
  signal.addEventListener("abort", () => {
    for (const disposable of disposables.reverse()) disposable.dispose();
  });

  const SIZES = [11, 12, 13, 14, 16, 18, 20, 22, 24, 28, 32];
  const saved = remembered();
  let size = SIZES.includes(saved.size) ? saved.size : 13;
  let steps = [];
  let step = 0;
  let current = { diagnostics: [], queries: [], highlights: [], rewritten: "", stripped: "", fixed: "" };
  const refreshed = owned(new monaco.Emitter());

  const options = {
    theme: theme(),
    automaticLayout: true,
    minimap: { enabled: false },
    fontSize: size,
    scrollBeyondLastLine: false,
    wordBasedSuggestions: "off",
    "semanticHighlighting.enabled": true,
  };
  const models = {
    python: owned(monaco.editor.createModel(SOURCE, "python")),
    schema: owned(monaco.editor.createModel(SCHEMA, "sql")),
    before: owned(monaco.editor.createModel("", "sql")),
    config: owned(monaco.editor.createModel(CONFIG, "ini")),
  };
  const editor = owned(monaco.editor.create(root.querySelector("[data-source]"), { ...options, model: models.python }));
  const views = new Map();
  const files = root.querySelectorAll("[data-file]");
  const tabs = root.querySelectorAll("[data-tab]");
  const output = owned(
    monaco.editor.create(root.querySelector("[data-json]"), {
      ...options,
      language: "json",
      readOnly: true,
    }),
  );
  const dialect = root.querySelector("[data-dialect]");
  let language = "python";
  const version = root.querySelector("[data-version]");
  const linked = root.querySelector("[data-link-status]");
  const example = root.querySelector("[data-example]");
  const stepper = root.querySelector("[data-steps]");
  const picker = root.querySelector("[data-step-select]");
  const notes = root.querySelector("[data-notes]");
  const present = root.querySelector("[data-present]");
  const opener = root.querySelector("[data-open]");
  const option = (value, textContent) => Object.assign(document.createElement("option"), { value, textContent });
  const custom = Object.assign(option(-1, "Steps"), { hidden: true });
  example.replaceChildren(custom, ...examples.map(({ name }, index) => option(index, name)));
  example.value = 0;
  const chosen = () => (steps.length ? -1 : 0);
  example.addEventListener("change", async () => {
    const picked = examples[example.value];
    try {
      if (picked.file) await openFile();
      else if (picked.deck) begin(await fetchDeck(picked.deck));
      else {
        begin(null);
        restore(picked);
      }
    } catch (error) {
      linked.textContent = String(error.message ?? error);
    }
  });

  function request(op, offset = 0) {
    return {
      op,
      offset,
      source: models.python.getValue(),
      schema: models.schema.getValue(),
      before: models.before.getValue(),
      dialect: dialect.value,
      config: models.config.getValue(),
    };
  }

  function open(name) {
    views.set(editor.getModel(), editor.saveViewState());
    editor.setModel(models[name]);
    editor.restoreViewState(views.get(models[name]) ?? null);
    for (const tab of files) tab.setAttribute("aria-selected", String(tab.dataset.file === name));
  }

  function show(name) {
    for (const tab of tabs) tab.setAttribute("aria-selected", String(tab.dataset.tab === name));
    for (const panel of root.querySelectorAll("[data-panel]")) panel.hidden = panel.dataset.panel !== name;
  }

  function begin(deck, at = 0) {
    steps = deck ? unfold(deck) : [];
    custom.textContent = deck?.title || "Steps";
    custom.hidden = !deck;
    stepper.hidden = !steps.length;
    picker.replaceChildren(...steps.map(({ title }, index) => option(index, `${index + 1}/${steps.length} ${title}`)));
    if (steps.length) go(at);
    else {
      root.querySelector('[data-tab="notes"]').hidden = true;
      if (root.querySelector('[data-tab="notes"][aria-selected="true"]')) show("problems");
    }
  }

  function go(at) {
    step = Math.max(0, Math.min(steps.length - 1, at));
    const here = steps[step];
    picker.value = step;
    root.querySelector('[data-step="-1"]').disabled = step === 0;
    root.querySelector('[data-step="1"]').disabled = step === steps.length - 1;
    notes.replaceChildren(
      ...here.notes.split(/\n\s*\n/).filter(Boolean).map((text) => Object.assign(document.createElement("p"), { textContent: text })),
    );
    root.querySelector('[data-tab="notes"]').hidden = !here.notes;
    restore(here);
    if (here.file) open(here.file);
    if (here.panel) show(here.panel);
    else if (selected(tabs) === "notes" && !here.notes) show("problems");
  }

  const selected = (all) => [...all].find((tab) => tab.getAttribute("aria-selected") === "true")?.dataset.tab;

  function replace(model, text) {
    if (model.getValue() === text) return;
    model.pushStackElement();
    model.pushEditOperations([], [{ range: model.getFullModelRange(), text }], () => null);
    model.pushStackElement();
  }

  function zoom(by) {
    size = SIZES[Math.max(0, Math.min(SIZES.length - 1, SIZES.indexOf(size) + by))];
    for (const each of monaco.editor.getEditors()) each.updateOptions({ fontSize: size });
    root.style.setProperty("--sqlty-font", `${size}px`);
    remember({ size });
  }

  async function presenting(on) {
    root.classList.toggle("sqlty-present", on);
    present.setAttribute("aria-pressed", String(on));
    present.textContent = on ? "Exit" : "Present";
    try {
      if (on && !document.fullscreenElement) await root.requestFullscreen?.();
      if (on) await navigator.keyboard?.lock?.(["Escape"]);
      else navigator.keyboard?.unlock?.();
      if (!on && document.fullscreenElement) await document.exitFullscreen();
    } catch {
    }
  }

  async function openFile() {
    const input = Object.assign(document.createElement("input"), { type: "file", accept: ".json,application/json" });
    const file = await new Promise((resolve) => {
      input.addEventListener("change", () => resolve(input.files[0]));
      input.addEventListener("cancel", () => resolve(null));
      input.click();
    });
    if (file) take(JSON.parse(await file.text()));
    example.value = chosen();
  }

  function take(found) {
    if (Array.isArray(found?.steps)) begin(found);
    else {
      begin(null);
      restore(found);
    }
  }

  owned(monaco.languages.registerDocumentSemanticTokensProvider("python", {
    onDidChange: refreshed.event,
    getLegend: () => ({ tokenTypes: LEGEND, tokenModifiers: MODIFIERS }),
    provideDocumentSemanticTokens(model) {
      const data = [];
      let line = 0;
      let column = 0;
      for (const [start, end, kind, modifiers] of current.highlights) {
        const bits = modifiers.reduce((bits, name) => bits | (1 << MODIFIERS.indexOf(name)), 0);
        let from = start;
        for (const piece of model.getValue().slice(start, end).split("\n")) {
          const at = model.getPositionAt(from);
          if (piece.length) {
            const deltaLine = at.lineNumber - 1 - line;
            data.push(deltaLine, deltaLine ? at.column - 1 : at.column - 1 - column);
            data.push(piece.length, LEGEND.indexOf(kind), bits);
            line = at.lineNumber - 1;
            column = at.column - 1;
          }
          from += piece.length + 1;
        }
      }
      return { data: new Uint32Array(data) };
    },
    releaseDocumentSemanticTokens() {},
  }));

  async function tagged(source) {
    const worker = await (await monaco.typescript.getTypeScriptWorker())(models.python.uri);
    return worker.templates(source);
  }

  async function located(op, model, position) {
    const offset = model.getOffsetAt(position);
    if (language === "python") return ask(request(op, offset));
    const eslint = language === "typescript" && linting();
    const held = eslint ? queries(await tagged(model.getValue()), eslint.dialect, eslint.targets) : goQueries(goChecked());
    const query = held.find((query) => query.at(offset) !== undefined);
    if (!query) return null;
    const found = ask({ ...request(op, query.at(offset)), ...(eslint && { dialect: eslint.dialect, config: eslint.config }), source: "", sql: query.sql });
    if (found?.start === undefined) return found;
    const [start, end] = query.range(found.start, found.end);
    return op === "complete" ? { ...found, start: Math.min(start, offset), end: offset } : { ...found, start, end };
  }

  const completions = {
    triggerCharacters: [" ", ".", ","],
    async provideCompletionItems(model, position) {
      const found = await located("complete", model, position);
      if (!found?.items) return { suggestions: [] };
      const range = monaco.Range.fromPositions(
        model.getPositionAt(found.start),
        model.getPositionAt(found.end),
      );
      const kinds = monaco.languages.CompletionItemKind;
      return {
        suggestions: found.items.map((item, rank) => {
          const snippet = item.kind === "keyword" && item.detail;
          return {
            label: item.label,
            kind:
              { column: kinds.Field, result: kinds.Field, cte: kinds.Module, function: kinds.Function, keyword: kinds.Keyword, value: kinds.EnumMember }[
                item.kind
              ] ?? kinds.Struct,
            detail: snippet ? "clause" : [item.kind, item.sql_type, item.detail].filter(Boolean).join(" "),
            insertText: snippet || (item.kind === "function" ? `${item.label}(` : item.label),
            insertTextRules: snippet ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
            sortText: String(rank).padStart(4, "0"),
            range,
          };
        }),
      };
    },
  };
  for (const id of ["python", "typescript", "go"]) owned(monaco.languages.registerCompletionItemProvider(id, completions));

  const quickFixes = {
    provideCodeActions(model, range, context) {
      const actions = context.markers.flatMap((marker) => {
        const found = current.diagnostics.find(
          (diagnostic) =>
            diagnostic.rule === marker.code &&
            diagnostic.message === marker.message &&
            diagnostic.fix.length &&
            model.getPositionAt(diagnostic.start).lineNumber === marker.startLineNumber &&
            model.getPositionAt(diagnostic.start).column === marker.startColumn,
        );
        if (!found) return [];
        return [
          {
            title: `Fix ${found.rule}`,
            kind: "quickfix",
            diagnostics: [marker],
            isPreferred: true,
            edit: {
              edits: found.fix.map((edit) => ({
                resource: model.uri,
                versionId: model.getVersionId(),
                textEdit: {
                  range: monaco.Range.fromPositions(
                    model.getPositionAt(edit.start),
                    model.getPositionAt(edit.end),
                  ),
                  text: edit.replacement,
                },
              })),
            },
          },
        ];
      });
      return { actions, dispose() {} };
    },
  };
  for (const id of ["python", "typescript", "go"]) owned(monaco.languages.registerCodeActionProvider(id, quickFixes));

  const hovers = {
    async provideHover(model, position) {
      const found = await located("hover", model, position);
      if (!found?.contents) return null;
      return {
        range: monaco.Range.fromPositions(
          model.getPositionAt(found.start),
          model.getPositionAt(found.end),
        ),
        contents: [{ value: found.contents }],
      };
    },
  };
  for (const id of ["python", "typescript", "go"]) owned(monaco.languages.registerHoverProvider(id, hovers));

  const signatureHelp = {
    signatureHelpTriggerCharacters: ["(", ","],
    signatureHelpRetriggerCharacters: [","],
    async provideSignatureHelp(model, position) {
      const found = await located("signature", model, position);
      if (!found?.signatures) return null;
      const signatures = found.signatures.map((signature) => ({
        label: signature.label,
        documentation: { value: `[Documentation](${signature.url})` },
        parameters: signature.parameters.map((label) => ({ label })),
      }));
      return {
        value: {
          signatures,
          activeSignature: found.active_signature,
          activeParameter: found.active_parameter,
        },
        dispose() {},
      };
    },
  };
  for (const id of ["python", "typescript", "go"]) owned(monaco.languages.registerSignatureHelpProvider(id, signatureHelp));

  function linting() {
    const read = eslintOptions(models.config.getValue());
    const settings = settingsOf(read.options ?? {});
    return { ...settings, dialect: settings.dialect ?? dialect.value, error: read.error, off: read.options === null };
  }

  async function linted() {
    const { error, off, ...settings } = linting();
    if (error) return { error };
    const schema = models.schema.getValue();
    const source = models.python.getValue();
    const found = off
      ? { diagnostics: [], queries: [] }
      : lint(source, await tagged(source), {
          ...settings,
          engine: ask,
          schema: schema.trim() && { key: `schema.sql@${models.schema.getVersionId()}`, text: () => schema },
        });
    const driver = drivers[settings.driver ?? "postgres"];
    const typed = (sqlType, nullable, pythonType) => `${tsType(sqlType, driver, settings.overrides, pythonType)}${nullable ? " | null" : ""}`;
    const queries = found.queries.map((query) => ({
      ...query,
      row_type: query.type,
      columns: query.columns.map((column) => ({ ...column, type: typed(column.sql_type, column.nullable, column.python_type) })),
      params: query.params.map((param) => ({ ...param, type: typed(param.sql_type) })),
    }));
    return { ...found, queries, highlights: [], fixed: fixed(source, found.diagnostics) };
  }

  function vetted() {
    const found = goChecked();
    if (found.error) return found;
    const queries = found.queries.map((query) => ({
      ...query,
      row_type: `sqlty.SQL[${query.row_type}, ${query.param_type}]`,
      columns: query.columns.map((column, index) => ({ ...column, type: query.types[index] || undefined })),
      params: [],
    }));
    return { ...found, queries, highlights: [], fixed: fixed(models.python.getValue(), found.diagnostics) };
  }

  let vet;
  function goChecked() {
    if (!vet) {
      vet = () => ({ error: "Loading the Go checker..." });
      loadGo()
        .then((loaded) => (vet = loaded), (error) => (vet = () => ({ error: `The Go checker did not load: ${error}` })))
        .then(() => language === "go" && !signal.aborted && refresh());
    }
    const base = request("query");
    return vet(models.python.getValue(), (asked) => ask({ ...base, source: "", ...asked }));
  }

  function fixed(source, diagnostics) {
    const edits = new Map(diagnostics.flatMap((found) => found.fix).map((edit) => [JSON.stringify(edit), edit]));
    for (const edit of [...edits.values()].sort((a, b) => b.start - a.start)) {
      source = source.slice(0, edit.start) + edit.replacement + source.slice(edit.end);
    }
    return source;
  }

  function speak(name) {
    if (name === "typescript" && !typed) {
      typed = true;
      monaco.typescript.typescriptDefaults.setModeConfiguration({
        completionItems: true,
        hovers: true,
        documentSymbols: true,
        definitions: true,
        references: true,
        documentHighlights: true,
        rename: true,
        diagnostics: true,
        documentRangeFormattingEdits: true,
        signatureHelp: true,
        onTypeFormattingEdits: true,
        codeActions: true,
        inlayHints: true,
      });
    }
    language = name;
    root.dataset.language = name;
    monaco.editor.setModelLanguage(models.python, name);
    root.querySelector('[data-file="python"]').textContent = { typescript: "queries.ts", go: "queries.go" }[name] ?? "queries.py";
    root.querySelector('[data-file="config"]').textContent = name === "typescript" ? "eslint.config.js" : "sqlty.toml";
    monaco.editor.setModelLanguage(models.config, name === "typescript" ? "javascript" : "ini");
    for (const python of root.querySelectorAll("[data-python]")) python.hidden = name !== "python";
  }

  let turn = 0;
  async function refresh() {
    const mine = ++turn;
    const answer = await ({ typescript: linted, go: vetted }[language]?.() ?? ask(request("analyze")));
    if (mine !== turn || signal.aborted) return;
    const problems = root.querySelector("[data-problems]");
    if (answer.error) {
      problems.textContent = answer.error;
      return;
    }
    current = answer;
    const schema = answer.schema_diagnostics ?? [];
    marked(models.python, answer.diagnostics);
    marked(models.schema, schema);
    listed(problems, [...answer.diagnostics, ...schema.map((found) => ({ ...found, file: "schema" }))], "No problems.");
    root.querySelector('[data-tab="problems"]').textContent = `Problems (${answer.diagnostics.length + schema.length})`;
    root.querySelector("[data-types]").replaceChildren(...answer.queries.map(describe));
    const json = [
      ...answer.diagnostics.map((found) => checked(found, models.python, "queries.py")),
      ...schema.map((found) => checked(found, models.schema, "schema.sql")),
    ];
    output.setValue(JSON.stringify(json, null, 2));
    refreshed.fire();
    if (language === "python") refreshBreaking(answer.diagnostics.some((found) => found.rule === "internal-error"));
  }

  function marked(model, diagnostics) {
    monaco.editor.setModelMarkers(
      model,
      "sqlty",
      diagnostics.map((found) => {
        const start = model.getPositionAt(found.start);
        const end = model.getPositionAt(found.end);
        return {
          startLineNumber: start.lineNumber,
          startColumn: start.column,
          endLineNumber: end.lineNumber,
          endColumn: end.column,
          message: found.message,
          code: found.rule,
          source: "sqlty",
          severity: found.severity === "error" ? monaco.MarkerSeverity.Error : monaco.MarkerSeverity.Warning,
          tags: found.rule === "unused-cte" ? [monaco.MarkerTag.Unnecessary] : [],
        };
      }),
    );
  }

  function refreshBreaking(crashed) {
    const list = root.querySelector("[data-breaking]");
    const tab = root.querySelector('[data-tab="breaking"]');
    tab.textContent = "Breaking";
    if (crashed) {
      list.replaceChildren(tag("li", "sqlty crashed: see Problems."));
      return;
    }
    if (!models.before.getValue().trim()) {
      list.replaceChildren(tag("li", "Paste the schema before a change into before.sql to see what schema.sql breaks."));
      return;
    }
    const answer = ask(request("breaking"));
    if (answer.error) {
      list.textContent = answer.error;
      return;
    }
    listed(list, answer.diagnostics, "Nothing breaks.");
    tab.textContent = `Breaking (${answer.diagnostics.length})`;
  }

  function listed(list, diagnostics, empty) {
    list.replaceChildren(
      ...diagnostics.map((found) => {
        const file = found.file ?? "python";
        const item = document.createElement("li");
        item.dataset.severity = found.severity;
        const at = models[file].getPositionAt(found.start);
        const rule = Object.assign(document.createElement("a"), {
          href: new URL(`../reference/rules/${found.rule}/`, location.href).href,
          textContent: found.rule,
          title: `The ${found.rule} rule`,
        });
        const button = Object.assign(document.createElement("button"), { type: "button" });
        const where = `${found.file ? "schema.sql:" : ""}${at.lineNumber}:${at.column}`;
        button.append(tag("span", where, "sqlty-at"), " ", ...coded(found.message));
        button.addEventListener("click", () => {
          open(file);
          editor.setPosition(at);
          editor.revealPositionInCenter(at);
          editor.focus();
        });
        item.append(button, rule);
        return item;
      }),
    );
    if (!diagnostics.length) list.replaceChildren(tag("li", empty));
  }

  function checked(found, model, file) {
    const at = (offset) => {
      const { lineNumber, column } = model.getPositionAt(offset);
      return { line: lineNumber, column };
    };
    return {
      file,
      rule: found.rule,
      message: found.message,
      severity: found.severity,
      line: found.line,
      start: at(found.start),
      end: at(found.end),
      fix: found.fix.map((edit) => ({ start: at(edit.start), end: at(edit.end), replacement: edit.replacement })),
    };
  }

  function session() {
    const edited = {
      source: models.python.getValue(),
      schema: models.schema.getValue(),
      ...(models.before.getValue() && { before: models.before.getValue() }),
      dialect: dialect.value,
      config: models.config.getValue(),
      ...(language !== "python" && { language }),
    };
    return steps.length ? { ...edited, steps: fold(steps).steps, step } : edited;
  }

  function restore(saved) {
    speak(["typescript", "go"].includes(saved.language) ? saved.language : "python");
    const config = saved.driver === "pg" ? ESLINT_CONFIG.replace('driver: "postgres"', 'driver: "pg"').replace(', transform: "{type}[]"', "") : ESLINT_CONFIG;
    const pairs = [[models.python, saved.source], [models.schema, saved.schema], [models.before, saved.before ?? ""], [models.config, "driver" in saved ? config : saved.config]];
    for (const [model, value] of pairs) {
      if (typeof value === "string") replace(model, value);
    }
    if ([...dialect.options].some((option) => option.value === saved.dialect)) dialect.value = saved.dialect;
    later();
  }

  async function fetchDeck(url) {
    if (!url) return null;
    const response = await fetch(new URL(url, location.href));
    if (!response.ok) throw new Error(`Cannot load the steps of ${url}: ${response.status}.`);
    return response.json();
  }

  function remembered() {
    try {
      return JSON.parse(localStorage.getItem("sqlty-playground")) ?? {};
    } catch {
      return {};
    }
  }

  function remember(change) {
    try {
      localStorage.setItem("sqlty-playground", JSON.stringify({ ...remembered(), ...change }));
    } catch {
    }
  }

  async function share() {
    const hash = await encode(session());
    const url = new URL(location.href);
    url.hash = hash;
    const fits = url.href.length <= MAX_LINK;
    history.replaceState(null, "", fits ? url : url.pathname + url.search);
    unembedded();
    linked.textContent = fits ? fellBack : `Too large to share as a link (${url.href.length} characters).`;
    return fits ? url.href : null;
  }

  function unembedded() {
    const url = new URL(location.href);
    url.searchParams.delete("embed");
    opener.href = url.href;
  }

  function describe(query) {
    const item = document.createElement("li");
    const head = document.createElement("div");
    head.append(tag("span", `line ${query.line}`, "sqlty-at"), " ", tag("code", query.row_type ?? "untyped"));
    const grid = tag("div", "", "sqlty-columns");
    const row = (kind, name, type, sql, notes = []) => {
      grid.append(tag("code", name, kind), tag("code", type ?? "?"), tag("span", sql ?? ""));
      if (!notes.length) return;
      const why = tag("div", "", "sqlty-why");
      why.append(...notes);
      grid.append(why);
    };
    for (const column of query.columns) row("column", column.name, column.type, column.sql_type, explain(column));
    for (const param of query.params) {
      row("param", param.name ?? `#${param.index}`, param.type, param.nullable === false ? "parameter, NOT NULL" : "parameter");
    }
    item.append(head, grid);
    return item;
  }

  const tag = (name, text, className = "") => Object.assign(document.createElement(name), { textContent: text, className });

  const coded = (message) => message.split(/`([^`]+)`/).map((part, index) => (index % 2 ? tag("code", part) : part));

  function explain(column) {
    const rules = [column.type_rule, column.nullability_rule].filter(
      (rule, index, all) => rule && all.findIndex((other) => other?.id === rule.id) === index,
    );
    return rules.map((rule) => {
      const parts = [
        column.type_rule?.id === rule.id && "type",
        column.nullability_rule?.id === rule.id && "nullability",
      ].filter(Boolean);
      const entry = document.createElement("p");
      entry.append(`${parts.join(" and ")} by `, tag("code", rule.id), `: ${rule.reasoning} `, tag("cite", rule.reference));
      return entry;
    });
  }

  let timer;
  const later = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      refresh();
      share();
    }, 150);
  };
  signal.addEventListener("abort", () => clearTimeout(timer));
  for (const model of Object.values(models)) model.onDidChangeContent(later);
  dialect.addEventListener("change", later);
  for (const tab of files) tab.addEventListener("click", () => open(tab.dataset.file));
  for (const tab of tabs) tab.addEventListener("click", () => show(tab.dataset.tab));
  for (const button of root.querySelectorAll("[data-zoom]")) {
    button.addEventListener("click", () => zoom(Number(button.dataset.zoom)));
  }
  for (const button of root.querySelectorAll("[data-step]")) {
    button.addEventListener("click", () => go(step + Number(button.dataset.step)));
  }
  picker.addEventListener("change", () => go(Number(picker.value)));
  root.querySelector("[data-step-reset]").addEventListener("click", () => go(step));
  present.addEventListener("click", () => presenting(!root.classList.contains("sqlty-present")));
  document.addEventListener("fullscreenchange", () => {
    const editing = document.activeElement?.closest?.(".monaco-editor");
    if (!document.fullscreenElement && root.classList.contains("sqlty-present") && !editing) presenting(false);
  }, { signal });
  root.addEventListener("keydown", (event) => {
    if (event.target.closest?.(".monaco-editor")) event.stopPropagation();
  });
  document.addEventListener("keydown", (event) => {
    if (!root.contains(event.target) && !root.classList.contains("sqlty-present")) return;
    if (event.target.closest?.(".monaco-editor")) return;
    const mod = event.ctrlKey || event.metaKey;
    if (mod && (event.key === "=" || event.key === "+" || event.key === "-")) zoom(event.key === "-" ? -1 : 1);
    else if (mod && event.shiftKey && event.key.toLowerCase() === "f") presenting(!root.classList.contains("sqlty-present"));
    else if (event.key === "Escape" && root.classList.contains("sqlty-present") && event.target.tagName !== "SELECT") {
      presenting(false);
    } else if (steps.length && (event.key === "PageDown" || event.key === "PageUp")) {
      go(step + (event.key === "PageDown" ? 1 : -1));
    } else return;
    event.preventDefault();
    event.stopPropagation();
  }, { capture: true, signal });
  root.addEventListener("dragover", (event) => event.preventDefault());
  root.addEventListener("drop", async (event) => {
    const [file] = event.dataTransfer.files;
    if (!file || !file.name.endsWith(".json")) return;
    event.preventDefault();
    try {
      take(JSON.parse(await file.text()));
      example.value = chosen();
    } catch (error) {
      linked.textContent = `${file.name}: ${error.message}`;
    }
  });
  resizable(root.querySelector("[data-splitter]"), root.querySelector(".sqlty-console"));
  const menu = root.querySelector("#sqlty-commands");
  anchored(menu, root.querySelector("[data-commands]"), () => menu.querySelector("[role=menuitem]").focus());
  menu.addEventListener("click", (event) => event.target.closest("[role=menuitem]") && menu.hidePopover());
  menu.addEventListener("keydown", (event) => {
    const items = [...menu.querySelectorAll("[role=menuitem]")];
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    items.at((items.indexOf(document.activeElement) + step) % items.length).focus();
  });
  const format = () => ask(request("format")).formatted;
  const commands = [
    ["fix", "fixed", "Fix All in File"],
    ["rewrite", "rewritten", "Wrap Queries in SQL[T]"],
    ["strip", "stripped", "Strip SQL[T] Wrappers"],
    ["format", format, "Format Queries in File"],
  ];
  for (const [button, made, title] of commands) {
    const run = async () => {
      await refresh();
      const model = models.python;
      const text = typeof made === "function" ? made() : current[made];
      if (text === undefined || text === model.getValue()) return;
      open("python");
      editor.pushUndoStop();
      editor.executeEdits("sqlty", [{ range: model.getFullModelRange(), text }]);
      editor.pushUndoStop();
    };
    root.querySelector(`[data-${button}]`).addEventListener("click", run);
    editor.addAction({ id: `sqlty.${button}`, label: `sqlty: ${title}`, contextMenuGroupId: "sqlty", run });
  }
  const copyLink = async () => {
    const link = await share();
    if (!link) return;
    await navigator.clipboard.writeText(link);
    linked.textContent = "Link copied.";
  };
  root.querySelector("[data-copy-link]").addEventListener("click", copyLink);

  const running = fellBack ? "" : (RELEASE ?? "");
  version.replaceChildren(new Option("main", "", false, !running));
  if (running) version.append(new Option(running, running, true, true));
  linked.textContent = fellBack;
  let releases;
  const listReleases = () =>
    (releases ??= versions()
      .then((found) => {
        const all = found.includes(running) || !running ? found : [running, ...found];
        version.replaceChildren(new Option("main", "", false, !running), ...all.map((name) => new Option(name, name, false, name === running)));
      })
      .catch((error) => {
        releases = undefined;
        linked.textContent = `No releases listed: ${error.message}`;
      }));
  version.addEventListener("pointerenter", listReleases);
  version.addEventListener("pointerdown", listReleases);
  version.addEventListener("focus", listReleases);
  version.addEventListener("change", async () => {
    const url = new URL(location.href);
    if (version.value) url.searchParams.set("version", version.value);
    else url.searchParams.delete("version");
    url.hash = await encode(session());
    location.assign(url);
  });
  editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyMod.Shift | monaco.KeyCode.KeyP, () =>
    editor.trigger("sqlty", "editor.action.quickCommand", null),
  );
  editor.addAction({ id: "sqlty.copyLink", label: "sqlty: Copy Share Link", contextMenuGroupId: "sqlty", run: copyLink });
  editor.addAction({
    id: "sqlty.explainRule",
    label: "sqlty: Explain Rule",
    contextMenuGroupId: "sqlty",
    run: () => {
      const model = editor.getModel();
      const offset = model.getOffsetAt(editor.getPosition());
      const found = model === models.python && current.diagnostics.find((d) => d.start <= offset && offset <= d.end);
      window.open(new URL(`../reference/rules/${found ? `${found.rule}/` : ""}`, location.href).href, "_blank", "noopener");
    },
  });
  window.addEventListener("hashchange", async () => {
    const saved = await decode(location.hash.slice(1));
    if (saved) resume(saved);
    unembedded();
  }, { signal });

  function resume(saved) {
    try {
      begin(Array.isArray(saved.steps) ? saved : null, saved.step ?? 0);
      restore(saved);
    } catch (error) {
      linked.textContent = String(error.message ?? error);
    }
    example.value = chosen();
  }

  function resizable(handle, panel) {
    let wanted = saved.console;
    const fit = () => {
      if (!wanted) return;
      const most = root.clientHeight - 10 * 16;
      root.style.setProperty("--sqlty-console", `${Math.max(48, Math.min(most, wanted))}px`);
    };
    const set = (height) => {
      wanted = Math.max(48, Math.min(root.clientHeight - 10 * 16, height));
      fit();
      remember({ console: wanted });
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(root);
    owned({ dispose: () => observer.disconnect() });
    handle.addEventListener("pointerdown", (event) => {
      handle.setPointerCapture(event.pointerId);
      const from = event.clientY;
      const height = panel.offsetHeight;
      const move = (moved) => set(height - (moved.clientY - from));
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", () => handle.removeEventListener("pointermove", move), { once: true });
    });
    handle.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
      event.preventDefault();
      set(panel.offsetHeight + (event.key === "ArrowUp" ? 32 : -32));
    });
  }

  document.modelContext
    ?.registerTool({
      name: "sqlty_check",
      description: "Type-check the SQL strings in Python source against a SQL schema with sqlty, and return the diagnostics. Arguments left out come from the playground's editor.",
      inputSchema: {
        type: "object",
        properties: {
          source: { type: "string", description: "Python source with SQL strings marked --sql" },
          schema: { type: "string", description: "CREATE TABLE statements" },
          dialect: { type: "string", enum: [...dialect.options].map((found) => found.value) },
        },
      },
      annotations: { readOnlyHint: true, untrustedContentHint: true },
      execute: async ({ source, schema, dialect: chosen } = {}) => {
        const asked = request("analyze");
        const config = language === "typescript" ? "" : asked.config;
        const answer = ask({ ...asked, config, source: source ?? asked.source, schema: schema ?? asked.schema, dialect: chosen ?? asked.dialect });
        if (answer.error) return JSON.stringify({ error: answer.error });
        const found = answer.diagnostics.map(({ rule, message, severity, line }) => ({ rule, message, severity, line }));
        return JSON.stringify({ diagnostics: found });
      },
    }, { signal })
    ?.catch(console.error);

  if (!new URLSearchParams(location.search).has("embed")) asking(root.querySelector("[data-ask]"), root.querySelector("[data-ask-open]"));

  async function asking(form, opener) {
    const llm = await import("./ask.js");
    if (!llm.supported()) return;
    const question = form.querySelector("[data-ask-question]");
    const picked = form.querySelector("[data-ask-model]");
    const status = form.querySelector("[data-ask-status]");
    const mib = (bytes) => `${Math.round(bytes / 2 ** 20)} MiB`;
    picked.replaceChildren(...llm.MODELS.map((model) => option(model.id, `${model.label} (${mib(model.bytes)})`)));
    picked.value = saved.model;
    picked.value ||= llm.MODELS[0].id;
    picked.addEventListener("change", () => remember({ model: picked.value }));
    let loaded;
    signal.addEventListener("abort", () => loaded?.instance.exit());
    let placed = false;
    editor.onDidFocusEditorText(() => (placed = editor.getModel() === models.python));
    opener.hidden = false;
    anchored(form, opener, () => question.focus());
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const button = form.querySelector("button");
      button.disabled = true;
      opener.setAttribute("aria-busy", "true");
      try {
        const model = llm.MODELS.find((found) => found.id === picked.value);
        if (loaded?.model !== model) {
          status.textContent = `Loading ${model.label}...`;
          await loaded?.instance.exit();
          const instance = await llm.wllama();
          const complete = await llm.loadModel(instance, model, {
            onProgress: (done, total) => (status.textContent = `Loading ${model.label}: ${mib(done)} of ${mib(total)}`),
          });
          loaded = { model, instance, complete };
        }
        const source = models.python.getValue();
        const cursor = placed && editor.getModel() === models.python ? editor.getPosition().lineNumber : models.python.getLineCount();
        const comment = models.python.getLineContent(cursor).match(/^\s*#\s*(\S.*)$/)?.[1];
        const asked = question.value.trim() || comment;
        if (!asked) throw new Error("Type a question, or put the cursor on a # comment in queries.py.");
        status.textContent = "Writing the query...";
        const { schema, dialect: chosenDialect, config } = request("analyze");
        const { sql, attempts } = await llm.answer({
          complete: (conversation) => {
            if (conversation.length > 2) status.textContent = `sqlty found problems, asking again (${(conversation.length - 2) / 2})...`;
            return loaded.complete(conversation);
          },
          engine: ask,
          schema,
          dialect: chosenDialect,
          config,
          question: asked,
          ...model.prompt,
        });
        const taken = new Set(source.match(/^\w+(?= =)/gm));
        let name = "answer";
        for (let n = 2; taken.has(name); n++) name = `answer_${n}`;
        const { rewritten } = attempts.at(-1);
        const typed = /^from sqlty import SQL$/m.test(source) && rewritten?.match(/^answer = SQL\[[\s\S]*/m)?.[0];
        const code = (typed ? typed.replace(/^answer/, name) : llm.python(sql, name)).trimEnd();
        const lines = source.split("\n");
        const added = asked === comment && !question.value.trim() ? [code] : ["", `# ${asked.replace(/\s+/g, " ")}`, code];
        lines.splice(cursor, 0, ...added.join("\n").split("\n"));
        const left = attempts.at(-1).problems.length;
        replace(models.python, lines.join("\n"));
        open("python");
        editor.revealLineNearTop(cursor + 1);
        status.textContent =
          `${model.label} wrote ${name}` +
          (attempts.length > 1 ? ` after ${attempts.length - 1} round(s) of sqlty feedback` : "") +
          (left ? `; ${left} problem(s) left` : "") + ".";
      } catch (error) {
        status.textContent = String(error.message ?? error);
      } finally {
        button.disabled = false;
        opener.removeAttribute("aria-busy");
      }
    });
  }

  navigator.serviceWorker?.ready.then((registration) => registration.active?.postMessage("playground"));
  if (saved.size) root.style.setProperty("--sqlty-font", `${size}px`);
  if (shared) resume(shared);
  else if (linkedDeck?.error) linked.textContent = String(linkedDeck.error.message ?? linkedDeck.error);
  else if (linkedDeck) resume(linkedDeck);
  unembedded();
  refresh();

  function anchored(popover, button, opened) {
    const place = () => {
      const box = button.getBoundingClientRect();
      const right = Math.min(innerWidth - 8, root.getBoundingClientRect().right);
      popover.style.top = `${box.bottom + 4}px`;
      popover.style.left = `${Math.max(8, Math.min(box.left, right - popover.offsetWidth))}px`;
    };
    popover.addEventListener("toggle", (event) => {
      const open = event.newState === "open";
      for (const type of ["scroll", "resize"]) (open ? addEventListener : removeEventListener)(type, place, { passive: true, signal });
      button.setAttribute("aria-expanded", open);
      if (!open) return;
      place();
      opened();
    });
  }
}

async function engine() {
  let ask;
  if (RELEASE) {
    try {
      const { wasm, engine } = await released(RELEASE);
      const glue = URL.createObjectURL(new Blob([engine], { type: "text/javascript" }));
      ask = await (await import(glue)).load(wasm);
      URL.revokeObjectURL(glue);
    } catch (error) {
      fellBack = `sqlty ${RELEASE} did not load (${error.message}), so this is main.`;
      const url = new URL(location.href);
      url.searchParams.delete("version");
      history.replaceState(null, "", url);
    }
  }
  ask ??= await load(await (await fetch(new URL("sqlty_wasm.wasm", import.meta.url))).arrayBuffer());
  return (request) => {
    try {
      return ask(request);
    } catch (error) {
      return { error: String(error) };
    }
  };
}

function loadMonaco() {
  return new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = `${MONACO}/loader.js`;
    script.onerror = reject;
    script.onload = () => {
      window.require.config({ paths: { vs: MONACO } });
      window.require(["vs/editor/editor.main"], () => resolve(window.monaco), reject);
    };
    document.head.append(script);
  });
}
