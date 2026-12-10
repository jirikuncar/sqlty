import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import { load } from "../npm/wasm/index.js";
import { monaco, offsetAt, vscode } from "../npm/wasm/lsp.js";

const wasm = new URL("../npm/wasm/sqlty_wasm.wasm", import.meta.url);
const request = { op: "analyze", source: 'q = "--sql\\nSELECT 1 AS n"' };
const typed = async (ask) => assert.equal((await ask)(request).queries[0].row_type, "tuple[int]");

test("the module next to the package", () => typed(load()));

test("a file path as a URL", () => typed(load(wasm.href)));

test("a path relative to the page", async () => {
  globalThis.location = { href: new URL("../npm/wasm/", import.meta.url).href };
  try {
    await typed(load("sqlty_wasm.wasm"));
  } finally {
    delete globalThis.location;
  }
});

test("bytes", async () => typed(load(await readFile(wasm))));

test("a response, or a promise of one", async () => {
  const bytes = await readFile(wasm);
  await typed(load(new Response(bytes)));
  await typed(load(Promise.resolve(new Response(bytes))));
});

test("a URL to fetch", async () => {
  const url = `data:application/wasm;base64,${(await readFile(wasm)).toString("base64")}`;
  await typed(load(url));
});

test("a failed response", async () => {
  await assert.rejects(load(new Response("", { status: 404, statusText: "Not Found" })), {
    message: "sqlty_wasm.wasm: 404 Not Found",
  });
});

test("the offset of a position, past a line's or the text's end the end of the text", () => {
  const text = "é\n𝄞x\n";
  assert.deepEqual(
    [[0, 1], [1, 2], [1, 9], [2, 0], [5, 0]].map(([line, character]) => offsetAt(text, { line, character })),
    [1, 4, 6, 6, 6],
  );
});

const at = (line, character) => ({ line, character });
const span = (line, from, to) => ({ start: at(line, from), end: at(line, to) });
const LIST = {
  isIncomplete: true,
  items: [
    { label: "users", kind: 22, labelDetails: { description: "public" }, sortText: "0000", textEdit: { range: span(0, 14, 15), newText: "users" } },
    { label: "ORDER BY", kind: 15, detail: "clause", documentation: { kind: "markdown", value: "`ORDER BY`" }, insertTextFormat: 2, textEdit: { range: span(0, 14, 15), newText: "ORDER BY ${1}" } },
    { label: "x", kind: 1, documentation: "plain", textEdit: { range: span(0, 14, 15), newText: "x" } },
  ],
};
const HOVER = { contents: { kind: "markdown", value: "`id`" }, range: span(0, 7, 9) };
const HELP = {
  signatures: [{ label: "lower(text)", documentation: { kind: "markdown", value: "[Documentation](u)" }, parameters: [{ label: [6, 10] }] }],
  activeSignature: 0,
  activeParameter: 1,
};
const LOCATION = { uri: "file:///schema.sql", range: span(2, 2, 3) };
const DIAGNOSTIC = {
  range: span(0, 0, 6),
  severity: 2,
  code: "unused-cte",
  codeDescription: { href: "https://sqlty.kuncar.dev/reference/rules/unused-cte/" },
  source: "sqlty",
  message: "Unused",
  tags: [1],
  relatedInformation: [{ location: { uri: "file:///q.py", range: span(1, 0, 1) }, message: "here" }],
};
const PLAIN = { ...DIAGNOSTIC, severity: 1, relatedInformation: undefined };
const ACTION = {
  title: "Fix select-star",
  kind: "quickfix",
  isPreferred: true,
  edit: { documentChanges: [{ textDocument: { uri: "file:///q.py", version: null }, edits: [{ range: span(0, 7, 8), newText: "id" }] }] },
};

const made = (name) =>
  class {
    constructor(...args) {
      Object.assign(this, { made: name, args });
    }
  };

function vscodeApi() {
  const names = ["Position", "Range", "CompletionItem", "SnippetString", "MarkdownString", "Hover", "SignatureHelp", "SignatureInformation", "ParameterInformation", "Location", "Diagnostic", "DiagnosticRelatedInformation", "CodeAction"];
  const api = Object.fromEntries(names.map((name) => [name, made(name)]));
  api.WorkspaceEdit = class {
    replaced = [];
    replace(...args) {
      this.replaced.push(args);
    }
  };
  api.CompletionItemKind = { Struct: "struct", Snippet: "snippet", Text: "text" };
  api.DiagnosticSeverity = { Error: "error", Warning: "warning" };
  api.CodeActionKind = { QuickFix: "quickfix" };
  api.Uri = { parse: (uri) => `parsed ${uri}` };
  return api;
}

test("the VS Code adapter makes the API's objects of the engine's answers", () => {
  const adapter = vscode(vscodeApi());
  const range = (line, from, to) => adapter.range(span(line, from, to));
  const [users, clause, plain] = adapter.completion(LIST);
  assert.deepEqual(users.args, [{ label: "users", description: "public" }, "struct"]);
  assert.equal(users.insertText, "users");
  assert.equal(users.documentation, undefined);
  assert.deepEqual(clause.insertText.args, ["ORDER BY ${1}"]);
  assert.deepEqual(clause.documentation.args, ["`ORDER BY`"]);
  assert.deepEqual(plain.documentation.args, ["plain"]);
  assert.deepEqual(clause.range, range(0, 14, 15));
  assert.deepEqual(adapter.hover(HOVER).args[1], range(0, 7, 9));
  const help = adapter.signatureHelp(HELP);
  assert.deepEqual([help.activeSignature, help.activeParameter, help.signatures[0].parameters[0].args], [0, 1, [[6, 10]]]);
  assert.deepEqual(adapter.location(LOCATION).args, ["parsed file:///schema.sql", range(2, 2, 3)]);
  const found = adapter.diagnostic(DIAGNOSTIC);
  assert.deepEqual(found.args.slice(1), ["Unused", "warning"]);
  assert.deepEqual(found.code, { value: "unused-cte", target: "parsed https://sqlty.kuncar.dev/reference/rules/unused-cte/" });
  assert.equal(found.relatedInformation[0].args[1], "here");
  assert.equal(adapter.diagnostic(PLAIN).relatedInformation, undefined);
  const action = adapter.action(ACTION, "q.py", [found]);
  assert.deepEqual([action.args, action.isPreferred, action.edit.replaced], [["Fix select-star", "quickfix"], true, [["q.py", range(0, 7, 8), "id"]]]);
});

test("the Monaco adapter counts lines and columns from one", () => {
  const api = {
    Range: class {
      constructor(startLineNumber, startColumn, endLineNumber, endColumn) {
        Object.assign(this, { startLineNumber, startColumn, endLineNumber, endColumn });
      }
    },
    MarkerSeverity: { Error: 8, Warning: 4, Info: 2, Hint: 1 },
    languages: { CompletionItemKind: { Struct: 6, Snippet: 27, Text: 18 }, CompletionItemInsertTextRule: { InsertAsSnippet: 4 } },
    Uri: { parse: (uri) => `parsed ${uri}` },
  };
  const adapter = monaco(api);
  const range = (line, from, to) => adapter.range(span(line, from, to));
  const { incomplete, suggestions } = adapter.completion(LIST);
  assert.equal(incomplete, true);
  assert.deepEqual(
    suggestions.map(({ label, kind, insertTextRules, documentation }) => [label, kind, insertTextRules, documentation]),
    [
      [{ label: "users", description: "public" }, 6, undefined, undefined],
      ["ORDER BY", 27, 4, { value: "`ORDER BY`" }],
      ["x", 18, undefined, { value: "plain" }],
    ],
  );
  assert.deepEqual({ ...suggestions[0].range }, { startLineNumber: 1, startColumn: 15, endLineNumber: 1, endColumn: 16 });
  assert.deepEqual(adapter.hover(HOVER), { range: range(0, 7, 9), contents: [{ value: "`id`" }] });
  const help = adapter.signatureHelp(HELP);
  help.dispose();
  assert.deepEqual(help.value.signatures[0].documentation, { value: "[Documentation](u)" });
  assert.deepEqual(adapter.location(LOCATION), { uri: "parsed file:///schema.sql", range: range(2, 2, 3) });
  const marker = adapter.marker(DIAGNOSTIC);
  assert.deepEqual([marker.severity, marker.startLineNumber, marker.endColumn, marker.relatedInformation[0].resource], [4, 1, 7, "parsed file:///q.py"]);
  assert.equal(adapter.marker(PLAIN).relatedInformation, undefined);
  const model = { uri: "q.py", getVersionId: () => 3 };
  assert.deepEqual(adapter.action(ACTION, model, [marker]).edit.edits, [{ resource: "q.py", versionId: 3, textEdit: { range: range(0, 7, 8), text: "id" } }]);
});
