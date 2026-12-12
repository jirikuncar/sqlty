import assert from "node:assert/strict";
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { afterEach, beforeEach, test } from "node:test";
import { setTimeout } from "node:timers/promises";

import { activate, deactivate } from "../../extension";
import { server } from "./languageclient";
import { python } from "./python";
import {
  calls,
  CodeAction,
  CodeActionKind,
  commands,
  document,
  editor,
  extensions,
  fire,
  settings,
  ui,
  Uri,
  window,
  workspace,
} from "./vscode";

function sqlty(version: string): string {
  const path = join(mkdtempSync(join(tmpdir(), "sqlty-extension-")), "sqlty");
  writeFileSync(
    path,
    `#!/bin/sh\ncase "$*" in\n*--version*) echo "sqlty ${version}" ;;\n*rule*) echo "select-star  warn  d" ;;\n*) echo "[]" ;;\nesac\n`,
  );
  chmodSync(path, 0o755);
  return path;
}

const context = {
  subscriptions: [] as { dispose(): unknown }[],
  extensionUri: Uri.file(resolve(".")),
};

async function run(...names: string[]): Promise<unknown[]> {
  calls.length = 0;
  for (const name of names) {
    await commands.executeCommand(name);
  }
  return calls
    .filter(([name]) =>
      ["showErrorMessage", "showInformationMessage", "clipboard.writeText"].includes(name),
    )
    .map(([, text]) => text);
}

async function restarted(name: string): Promise<void> {
  while (!calls.some(([called]) => called === name)) {
    await setTimeout(5);
  }
}

const path = process.env.PATH;

beforeEach(() => {
  workspace.workspaceFolders = [
    { uri: Uri.file(mkdtempSync(join(tmpdir(), "sqlty-"))), name: "w" },
  ];
  ui.quickPick = () => undefined;
});

afterEach(async () => {
  await deactivate();
  context.subscriptions.splice(0).forEach((disposable) => disposable.dispose());
  settings.clear();
  workspace.isTrusted = true;
  process.env.PATH = path;
  server.starting = Promise.resolve();
  server.fails = false;
  server.actions = null;
  server.capabilities = {};
  server.clients.length = 0;
  window.activeTextEditor = undefined;
  window.visibleTextEditors = [];
});

test("Restricted Mode checks with the engine until the workspace is trusted", async () => {
  workspace.isTrusted = false;
  await activate(context as never);
  assert.deepEqual(await run("sqlty.checkWorkspace", "sqlty.fixAll", "sqlty.debugInformation"), [
    "sqlty: sqlty server is not running; see the logs.",
    "sqlty extension: unknown\nFake Code: 1.0.0 (desktop)\nWorkspace trusted: false\nChecks with: the bundled engine (Restricted Mode)",
    "sqlty: debug information copied to the clipboard.",
  ]);

  const found = sqlty("0.5.0");
  settings.set("sqlty.path", [found]);
  server.capabilities = {
    completionProvider: {},
    codeActionProvider: { codeActionKinds: ["source.fixAll.sqlty"] },
  };
  workspace.isTrusted = true;
  calls.length = 0;
  await fire("trust");
  await restarted("client.start");
  assert.deepEqual(
    calls.find(([name]) => name === "client.start"),
    ["client.start", found, "server"],
  );
  assert.deepEqual(await run("sqlty.fixAll", "sqlty.format", "sqlty.checkWorkspace"), [
    "sqlty: source.format.sqlty needs sqlty 0.6.0 or newer, found 0.5.0. Upgrade it: `uv add --dev 'sqlty>=0.6.0'` or `pip install -U sqlty`.",
    "sqlty: no problems outside the open files.",
  ]);
  const [info] = await run("sqlty.debugInformation");
  assert.equal(
    String(info).split("\n").slice(3).join("\n"),
    [
      "Checks with: sqlty server 0.5.0",
      `Command: ${found} server`,
      "Found in: sqlty.path",
      `sqlty.path: ${JSON.stringify([found])}`,
      "sqlty.interpreter: []",
      'sqlty.breaking: {"against":"","direction":"both"}',
      "sqlty.completion.enable: true",
      "sqlty.highlighting.enable: true",
      "Code actions: source.fixAll.sqlty",
      `Workspace folders: ${workspace.workspaceFolders![0].uri.fsPath}`,
    ].join("\n"),
  );
  const offered: string[] = [];
  ui.quickPick = (items) => {
    offered.push(...(items as { label: string }[]).map((item) => item.label));
    return undefined;
  };
  await run("sqlty.explainRule");
  assert.deepEqual(offered, ["select-star", "All rules"]);
});

test("settings, folders and the interpreter restart the server", async () => {
  process.env.PATH = "";
  const getExtension = extensions.getExtension;
  extensions.getExtension = (id) =>
    id === "ms-python.python" ? { packageJSON: { version: "1" } } : undefined;
  python.selected = undefined;
  server.capabilities = {};
  await activate(context as never);
  const missing =
    "sqlty: no sqlty found. Install sqlty in the selected interpreter, or set sqlty.path.";
  const [, , info] = await run("sqlty.checkWorkspace", "sqlty.fixAll", "sqlty.debugInformation");
  assert.deepEqual(
    calls.filter(([name]) => name === "showErrorMessage").map(([, text]) => text),
    [missing, missing],
  );
  assert.ok(String(info).endsWith(`Checks with: nothing (${missing})`), String(info));

  python.selected = sqlty("0.3.0");
  calls.length = 0;
  await fire("python");
  await restarted("output.warn");
  assert.deepEqual(calls.find(([name]) => name === "client.start")?.slice(2), [
    "-m",
    "sqlty",
    "server",
  ]);
  assert.match(
    String(calls.find(([name]) => name === "output.warn")?.[1]),
    /completion needs sqlty 0\.4\.0/,
  );
  assert.match(String((await run("sqlty.fixAll"))[0]), /source\.fixAll\.sqlty needs sqlty 0\.6\.0/);
  assert.match(
    String((await run("sqlty.debugInformation"))[0]),
    /\nCode actions: \nWorkspace folders: /,
  );

  calls.length = 0;
  await fire("configuration", { affectsConfiguration: () => false });
  assert.deepEqual(calls, []);
  settings.set("sqlty.interpreter", [python.selected]);
  await fire("configuration", { affectsConfiguration: (section: string) => section === "sqlty" });
  await restarted("client.start");
  calls.length = 0;
  await fire("folders");
  await restarted("client.start");
  workspace.workspaceFolders = undefined;
  extensions.getExtension = getExtension;
});

test("each outermost folder gets a server with its own settings", async () => {
  const [{ uri: first }] = workspace.workspaceFolders!;
  const second = Uri.file(mkdtempSync(join(tmpdir(), "sqlty-")));
  const nested = Uri.file(join(first.fsPath, "nested"));
  mkdirSync(nested.fsPath);
  workspace.workspaceFolders = [
    { uri: first, name: "first" },
    { uri: nested, name: "nested" },
    { uri: second, name: "second" },
    { uri: Uri.file("/missing"), name: "missing" },
  ];
  const old = sqlty("0.5.0");
  const current = sqlty("0.6.0");
  settings.set(`${first.fsPath}:sqlty.path`, [old]);
  settings.set(`${second.fsPath}:sqlty.path`, [current]);
  settings.set(`${nested.fsPath}:sqlty.path`, ["/nonexistent/sqlty"]);
  process.env.PATH = "";
  server.capabilities = {};
  calls.length = 0;
  await activate(context as never);
  assert.deepEqual(
    calls.filter(([name]) => name === "client.start"),
    [
      ["client.start", old, "server"],
      ["client.start", current, "server"],
    ],
  );

  const found = async (path: string) => {
    window.activeTextEditor = { document: document(path, "") };
    return String((await run("sqlty.fixAll"))[0]).match(/found (\S+)\./)?.[1];
  };
  assert.equal(await found(join(second.fsPath, "q.py")), "0.6.0");
  assert.equal(await found(join(nested.fsPath, "q.py")), "0.5.0");
  assert.equal(await found("/elsewhere/q.py"), "0.5.0");
  window.activeTextEditor = { document: document("/missing/q.py", "") };
  assert.deepEqual(await run("sqlty.fixAll"), [
    "sqlty: no sqlty found. Install sqlty in the selected interpreter, or set sqlty.path.",
  ]);
  window.activeTextEditor = undefined;
  assert.deepEqual(await run("sqlty.checkWorkspace"), [
    "sqlty: no problems outside the open files.",
  ]);
});

function lifecycle(): string[] {
  return calls
    .map(([name]) => name)
    .filter((name) => /^client\.|^output\.(warn|error)$/.test(name));
}

test("a change while the server starts restarts it once, after it has started", async () => {
  settings.set("sqlty.path", [sqlty("0.6.0")]);
  server.capabilities = { completionProvider: {} };
  let ready = () => {};
  server.starting = new Promise((resolve) => (ready = resolve));
  calls.length = 0;
  const activating = activate(context as never);
  await restarted("client.start");
  await fire("folders");
  await fire("python");
  ready();
  await activating;
  while (lifecycle().length < 3) {
    await setTimeout(5);
  }
  await setTimeout(20);
  assert.deepEqual(lifecycle(), ["client.start", "client.dispose", "client.start"]);
});

test("a server that did not start is replaced", async () => {
  settings.set("sqlty.path", [sqlty("0.6.0")]);
  server.capabilities = { completionProvider: {} };
  server.fails = true;
  await assert.rejects(activate(context as never), /Server initialization failed/);
  server.fails = false;
  calls.length = 0;
  await fire("folders");
  await restarted("client.start");
  assert.deepEqual(
    calls.filter(([name]) => name === "output.error").map(([, text]) => text),
    [
      "Stopping sqlty server failed: Error: Client is not running and can't be stopped. It's current state is: failed",
    ],
  );
});

test("opening a file drops its workspace check results", async () => {
  settings.set("sqlty.path", [sqlty("0.6.0")]);
  await activate(context as never);
  const opened = document("/w/a.py", "");
  const [collection] = context.subscriptions.filter(
    (disposable) => "entries" in disposable,
  ) as never as {
    entries: Map<string, unknown>;
    set(uri: Uri, found: unknown[]): void;
  }[];
  collection.set(opened.uri, []);
  await fire("open", opened);
  assert.equal(collection.entries.size, 0);
});

test("a source action asks the server of the file, not every code action provider", async () => {
  settings.set("sqlty.path", [sqlty("0.6.0")]);
  server.capabilities = { codeActionProvider: { codeActionKinds: ["source.rewrite.sqlty"] } };
  await activate(context as never);
  const opened = document("/w/q.py", "q = 1\n");
  window.activeTextEditor = { document: opened };
  assert.deepEqual(await run("sqlty.rewrite"), [
    "sqlty: source.rewrite.sqlty changes nothing in this file.",
  ]);
  const rewrite = new CodeAction(
    "sqlty: rewrite",
    CodeActionKind.Empty.append("source.rewrite.sqlty"),
  );
  rewrite.edit = {} as never;
  server.actions = [{ command: "other" }, rewrite];
  calls.length = 0;
  await commands.executeCommand("sqlty.rewrite");
  const [, method, params] = calls.find(([name]) => name === "client.sendRequest")!;
  assert.equal(method, "textDocument/codeAction");
  assert.deepEqual((params as { textDocument: unknown; context: unknown }).textDocument, {
    uri: opened.uri.toString(),
  });
  assert.deepEqual((params as { context: unknown }).context, {
    diagnostics: [],
    only: ["source.rewrite.sqlty"],
  });
  assert.deepEqual(calls.at(-1), ["workspace.applyEdit", rewrite.edit]);
});

test("the strings the server reads are painted after each check of a visible file", async () => {
  settings.set("sqlty.path", [sqlty("0.6.0")]);
  const legend = { tokenTypes: ["keyword"], tokenModifiers: [] };
  const folder = workspace.workspaceFolders![0].uri.fsPath;
  const opened = document(join(folder, "q.py"), "q = 1\n");
  const shown = editor(opened);
  window.visibleTextEditors = [shown, editor(document(join(folder, "s.sql"), "", "sql"))];
  server.actions = { version: undefined, data: [0, 4, 1, 0, 0] };
  const requests = () => calls.filter(([name]) => name === "client.sendRequest");
  const checked = async () => {
    const { middleware } = server.clients.at(-1)!.clientOptions as {
      middleware: { handleDiagnostics(uri: Uri, found: unknown[], next: () => void): void };
    };
    calls.length = 0;
    middleware.handleDiagnostics(opened.uri, [], () => calls.push(["next"]));
    await setTimeout(5);
  };

  server.capabilities = { semanticTokensProvider: { legend } };
  await activate(context as never);
  await checked();
  assert.deepEqual([calls, shown.decorations.size], [[["next"]], 0]);
  await deactivate();
  context.subscriptions.splice(0).forEach((disposable) => disposable.dispose());

  server.capabilities = {
    semanticTokensProvider: { legend },
    experimental: { tokens: "sqlty/tokens" },
  };
  await activate(context as never);
  await checked();
  assert.deepEqual(requests(), [
    ["client.sendRequest", "sqlty/tokens", { textDocument: { uri: opened.uri.toString() } }],
  ]);
  const [ranges] = [...shown.decorations.values()];
  assert.deepEqual([ranges[0].start.character, ranges[0].end.character], [4, 5]);
  await fire("editors", [shown]);
  await setTimeout(5);
  assert.equal(requests().length, 2);
  await deactivate();
  assert.ok(
    [...shown.decorations.keys()].every((kind) => (kind as { disposed: boolean }).disposed),
  );
});
