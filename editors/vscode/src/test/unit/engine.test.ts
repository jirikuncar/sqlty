import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setImmediate } from "node:timers/promises";
import { beforeEach, test } from "node:test";

import type { AnalyzeRequest, Analysis } from "@sqlty/wasm";

import { loadEngine, startEngine } from "../../engine";
import { Painter } from "../../paint";
import {
  calls,
  CodeActionKind,
  Diagnostic,
  DiagnosticSeverity,
  DiagnosticTag,
  document,
  editor,
  fire,
  languages,
  output,
  Position,
  providers,
  Range,
  Uri,
  window,
  workspace,
} from "./vscode";

const fixture = (name: string) => {
  const path = resolve("fixture", name);
  return document(path, readFileSync(path, "utf8"), name.endsWith(".py") ? "python" : "sql");
};

async function started(...documents: ReturnType<typeof document>[]) {
  workspace.textDocuments = documents;
  const disposable = await startEngine(
    Uri.file(resolve(".")) as never,
    output() as never,
    new Painter(),
  );
  await setImmediate();
  return { disposable, collection: languages.collections.at(-1)! };
}

beforeEach(() => {
  calls.length = 0;
});

test("diagnostics follow open, changed, closed files and project edits", async () => {
  const q = fixture("q.py");
  const { disposable, collection } = await started(q, fixture("schema.sql"));
  const [found] = collection.entries.get(q.uri.toString())!;
  assert.equal(found.message, "SQL[tuple[int]] should be SQL[tuple[float | None]]");
  assert.equal(found.severity, DiagnosticSeverity.Error);
  assert.deepEqual(found.code, {
    value: "narrow-type",
    target: found.code && typeof found.code === "object" ? found.code.target : undefined,
  });
  assert.equal(collection.entries.size, 1);

  await fire("close", q);
  assert.equal(collection.entries.size, 0);
  await fire("open", q);
  await setImmediate();
  assert.equal(collection.entries.size, 1);
  await fire("close", q);
  await fire("change", { document: q });
  await setImmediate();
  assert.equal(collection.entries.size, 1);
  for (const kind of ["change", "create", "delete"]) {
    collection.clear();
    await fire(`watcher.${kind} **/*.{toml,sql}`);
    await setImmediate();
    assert.equal(collection.entries.size, 1);
  }
  disposable.dispose();
  assert.equal(providers.hover.length, 0);
  assert.equal(providers.signature.length, 0);
});

test("signature help comes from the engine", async () => {
  const q = fixture("q.py");
  const call = document(resolve("fixture", "call.py"), 'q = "--sql\\nSELECT left(name, 3, 4)"');
  const { disposable } = await started(q);
  const [signature] = providers.signature;
  const at = (text: string) => call.positionAt(call.getText().indexOf(text));
  const help = await signature.provideSignatureHelp(call, at("3"));
  assert.deepEqual(
    help.signatures.map((found: { label: string; documentation: { value: string } }) => [
      found.label,
      found.documentation.value,
    ]),
    [
      [
        "left(string: text, n: integer) -> text",
        "[Documentation](https://www.postgresql.org/docs/19/functions-string.html#FUNCTIONS-STRING-OTHER)",
      ],
    ],
  );
  assert.deepEqual(
    help.signatures[0].parameters.map((found: { label: [number, number] }) => found.label),
    [
      [5, 17],
      [19, 29],
    ],
  );
  assert.equal(help.activeParameter, 1);
  assert.equal((await signature.provideSignatureHelp(call, at("4"))).activeParameter, 2);
  assert.equal(await signature.provideSignatureHelp(q, new Position(0, 0)), undefined);
  disposable.dispose();
});

test("an unused CTE is faded as unnecessary", async () => {
  const text =
    'from sqlty import SQL\n\nq = SQL[tuple[int]]("--sql\\nWITH unused AS (SELECT 1) SELECT 2")\n';
  const unused = document(resolve("fixture", "unused.py"), text);
  const { disposable, collection } = await started(unused);
  const [found] = collection.entries.get(unused.uri.toString())!;
  assert.equal(found.message, "CTE `unused` is never read");
  assert.deepEqual(found.tags, [DiagnosticTag.Unnecessary]);
  disposable.dispose();
});

test("a broken project or engine answer is logged, and checks nothing", async () => {
  const broken = mkdtempSync(join(tmpdir(), "sqlty-engine-"));
  writeFileSync(join(broken, "sqlty.toml"), "schema = [");
  const style = mkdtempSync(join(tmpdir(), "sqlty-engine-"));
  writeFileSync(join(style, "sqlty.toml"), "import-style = 'bogus'");
  const a = document(join(broken, "a.py"), "x = 1");
  const b = document(join(style, "b.py"), "x = 1");
  const { disposable, collection } = await started(a, b);
  assert.deepEqual(collection.entries.get(a.uri.toString()), []);
  assert.deepEqual(collection.entries.get(b.uri.toString()), []);
  assert.deepEqual(
    calls.map(([name, message]) => [name, String(message).split(":")[0]]),
    [
      ["output.error", join(broken, "sqlty.toml")],
      ["output.error", "Unsupported import-style"],
    ],
  );
  const [completion] = providers.completion;
  assert.equal(await completion.provideCompletionItems(a, new Position(0, 0)), undefined);
  disposable.dispose();
});

test("completion, hover and quick fixes come from the engine", async () => {
  const q = fixture("q.py");
  const complete = fixture("complete.py");
  const { disposable, collection } = await started(q);
  const [completion] = providers.completion;
  const items = await completion.provideCompletionItems(complete, complete.positionAt(21));
  assert.deepEqual(
    items.map((item: { label: object; kind: number; detail: string; sortText: string }) => [
      item.label,
      item.kind,
      item.detail,
      item.sortText,
    ]),
    [
      [{ label: "id", description: "u" }, 4, "INT NULL", "0000"],
      [{ label: "name", description: "u" }, 4, "TEXT NULL", "0001"],
      [{ label: "score", description: "u" }, 4, "FLOAT NULL", "0002"],
    ],
  );
  assert.equal(await completion.provideCompletionItems(q, new Position(0, 0)), undefined);
  const upper = document(resolve("fixture", "upper.py"), 'q = "--sql\\nSELECT uppe"');
  const [called] = await completion.provideCompletionItems(upper, upper.positionAt(22));
  assert.deepEqual(
    [called.label, called.kind, called.insertText, called.detail],
    [
      { label: "upper", description: "upper(text) -> text (+2 more)" },
      2,
      "upper(",
      "upper(text) -> text (+2 more)",
    ],
  );

  const [hover] = providers.hover;
  const shown = await hover.provideHover(q, q.positionAt(70));
  assert.match(shown.contents.value, /^Table `public\.users`/);
  const { start, end } = shown.range;
  assert.equal(q.getText().slice(q.offsetAt(start), q.offsetAt(end)), "users");
  assert.equal(await hover.provideHover(q, new Position(0, 0)), undefined);

  const [quickFix] = providers.codeActions;
  const found = collection.entries.get(q.uri.toString())!;
  const other = new Diagnostic(new Range(0, 0, 0, 1), "m", DiagnosticSeverity.Warning);
  const [action] = quickFix.provideCodeActions(q, undefined, { diagnostics: [...found, other] });
  assert.equal(action.title, "Fix narrow-type");
  assert.deepEqual(action.edit.replaced[0][2], "tuple[float | None]");
  disposable.dispose();
});

test("go to definition and highlighting come from the engine", async () => {
  const q = fixture("q.py");
  const { disposable } = await started(q);
  const [definition] = providers.definition;
  const found = await definition.provideDefinition(q, q.positionAt(q.getText().indexOf("users")));
  assert.equal(found.uri.toString(), Uri.file(resolve("fixture", "schema.sql")).toString());
  assert.deepEqual(
    [found.range.start, found.range.end],
    [new Position(0, 13), new Position(0, 18)],
  );
  assert.equal(await definition.provideDefinition(q, new Position(0, 0)), undefined);
  disposable.dispose();
});

test("the strings the engine reads are painted in visible editors", async () => {
  const q = fixture("q.py");
  const shown = editor(q);
  window.visibleTextEditors = [shown];
  const { disposable } = await started(q);
  await setImmediate();
  const [first] = [...shown.decorations.values()]
    .flat()
    .sort((a, b) => a.start.line - b.start.line || a.start.character - b.start.character);
  assert.deepEqual([first.start, first.end], [new Position(2, 21), new Position(2, 26)]);
  shown.decorations.clear();
  await fire("editors", [shown]);
  await setImmediate();
  assert.notEqual(shown.decorations.size, 0);
  window.visibleTextEditors = [];
  disposable.dispose();
});

test("whole-file actions offer only the kinds asked for that change the file", async () => {
  const wrap = fixture("wrap.py");
  const { disposable } = await started();
  const [, whole] = providers.codeActions;
  const titles = async (only?: CodeActionKind) =>
    (await whole.provideCodeActions(wrap, undefined, { only })).map(
      (action: { title: string }) => action.title,
    );
  assert.deepEqual(await titles(), []);
  assert.deepEqual(await titles(CodeActionKind.QuickFix), []);
  assert.deepEqual(await titles(CodeActionKind.Empty.append("source")), [
    "sqlty: fix all",
    "sqlty: rewrite",
  ]);
  assert.deepEqual(await titles(CodeActionKind.Empty.append("source.format.sqlty")), []);
  const rewrite = await disposable.sourceActions(wrap as never, "source.rewrite.sqlty");
  assert.deepEqual(
    rewrite.map((action) => action.title),
    ["sqlty: rewrite"],
  );
  const markdown = document(wrap.uri.fsPath, wrap.getText(), "markdown");
  assert.deepEqual(await disposable.sourceActions(markdown as never, "source.rewrite.sqlty"), []);
  const broken = document(join(mkdtempSync(join(tmpdir(), "sqlty-engine-")), "c.py"), "x = 1");
  writeFileSync(join(broken.uri.fsPath, "..", "sqlty.toml"), "schema = [");
  assert.deepEqual(
    await whole.provideCodeActions(broken, undefined, {
      only: CodeActionKind.Empty.append("source"),
    }),
    [],
  );
  disposable.dispose();
});

test("a panic is an internal-error, and a new instance answers the next request", async () => {
  const engine = await loadEngine(Uri.file(resolve(".")) as never);
  const analyze = (request: object) => engine(request as AnalyzeRequest) as Analysis;
  const request = { op: "analyze", source: "q = 1", dialect: "postgres" };
  const crashed = analyze({ ...request, panic: "boom" });
  const [found, ...rest] = crashed.diagnostics;
  assert.deepEqual(rest, []);
  assert.equal(found.rule, "internal-error");
  assert.match(
    found.message,
    /^sqlty crashed checking this file: boom; please report it at https:\/\/github\.com\/jirikuncar\/sqlty\/issues\/new\?template=bug_report\.yml&title=Crash%3A%20boom&output=boom&version=/,
  );
  assert.equal(analyze({ ...request, panic: "again" }).diagnostics[0].rule, "internal-error");
  assert.deepEqual(analyze(request).diagnostics, []);
});
