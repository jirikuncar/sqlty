import * as assert from "node:assert/strict";
import { chmodSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import * as vscode from "vscode";

import { findServer, MINIMUM_VERSION, type Settings } from "../server";

suite("sqlty", () => {
  test("shows the diagnostics of sqlty check, and fixes them", async () => {
    const [folder] = vscode.workspace.workspaceFolders ?? [];
    const uri = vscode.Uri.joinPath(folder.uri, "q.py");
    const document = await vscode.workspace.openTextDocument(uri);
    await vscode.window.showTextDocument(document);

    const [diagnostic] = await diagnostics(uri, (found) => found.length > 0);
    assert.equal(diagnostic.source, "sqlty");
    assert.equal(diagnostic.message, "SQL[tuple[int]] should be SQL[tuple[float | None]]");
    assert.deepEqual(diagnostic.range, new vscode.Range(2, 8, 2, 18));
    const code = diagnostic.code as { value: string; target: vscode.Uri };
    assert.equal(code.value, "narrow-type");
    assert.equal(
      code.target.toString(true),
      "https://sqlty.kuncar.dev/reference/rules/narrow-type/",
    );

    const actions = await codeActions(uri, diagnostic.range, "source.fixAll.sqlty");
    const fixAll = actions.find((action) => action.kind?.value === "source.fixAll.sqlty");
    assert.ok(fixAll?.edit, "a fix-all action with an edit");
    assert.ok(await vscode.workspace.applyEdit(fixAll.edit));
    assert.match(document.getText(), /SQL\[tuple\[float \| None\]\]/);
    await diagnostics(uri, (found) => found.length === 0);
  });

  test("completes the columns of a table in a query string", async () => {
    const [folder] = vscode.workspace.workspaceFolders ?? [];
    const uri = vscode.Uri.joinPath(folder.uri, "complete.py");
    const document = await vscode.workspace.openTextDocument(uri);
    await vscode.window.showTextDocument(document);
    await diagnostics(uri, (found) => found.length > 0);

    await assertColumns(document);
  });

  test("completes the columns of a table in a TypeScript template", async () => {
    const [folder] = vscode.workspace.workspaceFolders ?? [];
    const uri = vscode.Uri.joinPath(folder.uri, "complete.ts");
    const document = await vscode.workspace.openTextDocument(uri);
    await vscode.window.showTextDocument(document);

    await assertColumns(document);
  });

  test("offers the closest column as the quick fix of unknown-column", async () => {
    const [folder] = vscode.workspace.workspaceFolders ?? [];
    const uri = vscode.Uri.joinPath(folder.uri, "typo.py");
    const document = await vscode.workspace.openTextDocument(uri);
    await vscode.window.showTextDocument(document);

    const [diagnostic] = await diagnostics(uri, (found) => found.length > 0);
    assert.equal(
      diagnostic.message,
      "column `surname` does not exist in `users`; did you mean `name`?",
    );

    const actions = await codeActions(uri, diagnostic.range, vscode.CodeActionKind.QuickFix.value);
    const fix = actions.find((action) => action.title === "Fix unknown-column");
    assert.ok(fix?.edit, "a quick fix with an edit");
    assert.ok(await vscode.workspace.applyEdit(fix.edit));
    assert.match(document.getText(), /SELECT id, name FROM users/);
  });

  test("highlights the SQL of marked strings, and no other string", async () => {
    const [folder] = vscode.workspace.workspaceFolders ?? [];
    const uri = vscode.Uri.joinPath(folder.uri, "highlight.py");
    const tokens = await vscode.commands.executeCommand<{ c: string; t: string }[]>(
      "_workbench.captureSyntaxTokens",
      uri,
    );
    const sql = (scope: string) =>
      tokens.filter((token) => token.t.split(" ").includes(scope)).map((token) => token.c);
    const keywords = ["SELECT", "FROM", "WHERE", "SELECT", "AS", "FROM", "SELECT", "FROM", "WHERE"];
    const interpolated = ["SELECT", "FROM", "SELECT", "FROM", "WHERE", "LIMIT"];
    interpolated.push("SELECT", "FROM", "SELECT", "FROM", "SELECT", "FROM");
    interpolated.push("INSERT", "INTO", "SELECT", "CAST", "AS");
    assert.deepEqual(sql("keyword.other.sql"), [...keywords, "SELECT", "FROM", ...interpolated]);
    assert.deepEqual(sql("support.function.sql"), ["count", "now"]);
    const comments = ["--sql", "-- note", "-- sql", "--sql", "--sql"];
    comments.push("--sql", "--sql", "--sql", "--sql", "--sql", "--sql");
    assert.deepEqual(sql("comment.line.double-dash.sql"), comments);
    assert.deepEqual(sql("comment.block.sql"), ["/* the", "key */"]);
    assert.deepEqual(sql("string.quoted.single.sql").join(""), "'it''s''{{literal}}'");
    const fields = tokens.filter(
      (token) =>
        token.t.includes("meta.embedded.sql") &&
        token.t.includes("constant.character.format.placeholder.other.python"),
    );
    assert.equal(fields.map((token) => token.c).join(""), "{}{}{}{}{}");
    const expressions = tokens.filter((token) => /\b(user_id|limit)\b/.test(token.c));
    assert.ok(expressions.every((token) => !token.t.includes("keyword.other.sql")));
    assert.deepEqual(sql("variable.parameter.sql"), ["%(id)s", "$1"]);
    assert.deepEqual(sql("constant.numeric.sql"), ["1", "1", "10", "2"]);
    const unmarked = ["SELECT plain", "SELECT raw", "SELECT data", "unmarked_"];
    const outside = tokens.filter(
      (token) =>
        token.t.includes("meta.embedded.sql") && unmarked.some((name) => token.c.includes(name)),
    );
    assert.deepEqual(outside, []);
  });

  const hosts = {
    ts: {
      keywords: "SELECT FROM WHERE AND SELECT FROM",
      escapes: "\\n\\`\\`",
      expressions: "id id",
    },
    js: {
      keywords: "SELECT FROM WHERE AND SELECT FROM",
      escapes: "\\n\\`\\`",
      expressions: "id id",
    },
    rs: {
      keywords: "SELECT FROM WHERE SELECT FROM SELECT FROM",
      escapes: '\\n\\"\\"',
      expressions: "",
    },
    go: { keywords: "SELECT FROM WHERE SELECT FROM", escapes: '\\n\\"\\"', expressions: "" },
  };
  for (const [extension, expected] of Object.entries(hosts)) {
    test(`highlights the SQL of marked strings in .${extension} files, and no other string`, async () => {
      const [folder] = vscode.workspace.workspaceFolders ?? [];
      const uri = vscode.Uri.joinPath(folder.uri, `highlight.${extension}`);
      const tokens = await vscode.commands.executeCommand<{ c: string; t: string }[]>(
        "_workbench.captureSyntaxTokens",
        uri,
      );
      const sql = tokens.filter((token) => token.t.includes("meta.embedded.sql"));
      const text = (scope: string, separator: string) =>
        sql
          .filter((token) => token.t.split(" ").some((name) => name.startsWith(scope)))
          .map((token) => token.c.trim())
          .join(separator);
      assert.equal(text("keyword.other.sql", " "), expected.keywords);
      assert.equal(text("constant.character.escape.sql", ""), expected.escapes);
      assert.equal(text("variable.other.readwrite", " "), expected.expressions);
      assert.deepEqual(
        sql.filter((token) => /plain|bytes/.test(token.c)),
        [],
      );
    });
  }

  test("wraps and strips the queries of a file from the Command Palette", async () => {
    const [folder] = vscode.workspace.workspaceFolders ?? [];
    const uri = vscode.Uri.joinPath(folder.uri, "wrap.py");
    const document = await vscode.workspace.openTextDocument(uri);
    await vscode.window.showTextDocument(document);
    const plain = document.getText();
    await diagnostics(uri, (found) => found.length > 0);

    const wrapped = /^q = SQL\[tuple\[int \| None\]\]\("--sql\\nSELECT id FROM users"\)$/m;
    assert.match(await untilText("sqlty.rewrite", document, (text) => wrapped.test(text)), wrapped);
    assert.equal(await untilText("sqlty.strip", document, (text) => text === plain), plain);
    await vscode.commands.executeCommand("workbench.action.files.revert");
  });

  test("wraps the queries of a file while another extension registers a code action provider", async () => {
    const [folder] = vscode.workspace.workspaceFolders ?? [];
    const uri = vscode.Uri.joinPath(folder.uri, "wrap.py");
    const document = await vscode.workspace.openTextDocument(uri);
    await vscode.window.showTextDocument(document);
    await diagnostics(uri, (found) => found.length > 0);

    const rewrite = vscode.commands.executeCommand("sqlty.rewrite");
    vscode.languages.registerCodeActionsProvider("*", { provideCodeActions: () => [] }).dispose();
    await rewrite;
    assert.match(document.getText(), /^q = SQL\[tuple\[int \| None\]\]/m);
    await vscode.commands.executeCommand("workbench.action.files.revert");
  });

  test("registers every command it contributes", async () => {
    const extension = vscode.extensions.getExtension("jirikuncar.sqlty");
    const contributed: { command: string; category: string }[] =
      extension?.packageJSON.contributes.commands;
    const registered = new Set(await vscode.commands.getCommands(true));
    assert.deepEqual(
      contributed.filter(({ command }) => !registered.has(command)),
      [],
    );
    assert.deepEqual(new Set(contributed.map(({ category }) => category)), new Set(["SQLTy"]));
    assert.equal(extension?.packageJSON.contributes.configuration.title, "SQLTy");
  });

  test("declares limited support for Restricted Mode", () => {
    const extension = vscode.extensions.getExtension("jirikuncar.sqlty");
    assert.equal(extension?.packageJSON.capabilities.untrustedWorkspaces.supported, "limited");
  });

  test("turns off rust-analyzer's string tokens, which paint over the marker grammar", () => {
    const extension = vscode.extensions.getExtension("jirikuncar.sqlty");
    assert.deepEqual(extension?.packageJSON.contributes.configurationDefaults, {
      "rust-analyzer.semanticHighlighting.strings.enable": false,
    });
  });
});

async function assertColumns(document: vscode.TextDocument): Promise<void> {
  const position = document.positionAt(document.getText().indexOf("u.") + 2);
  const sqlty = async () => {
    const list = await vscode.commands.executeCommand<vscode.CompletionList>(
      "vscode.executeCompletionItemProvider",
      document.uri,
      position,
      ".",
    );
    return list.items.filter((item) => item.sortText?.match(/^\d{4}$/));
  };
  let items = await sqlty();
  for (let tries = 0; items.length === 0 && tries < 50; tries++) {
    await new Promise((resolve) => setTimeout(resolve, 100));
    items = await sqlty();
  }
  assert.deepEqual(
    items.map((item) => item.label),
    ["id", "name", "score"].map((label) => ({ label, description: "u" })),
  );
}

suite("findServer", () => {
  const settings = (path: string[]): Settings => ({
    path,
    interpreter: [],
    breaking: { against: "", direction: "both" },
    completion: { enable: true },
    highlighting: { enable: true },
    typescript: { targets: [{ tag: "sql" }] },
  });

  test("skips a sqlty older than the minimum for a newer one further down", async () => {
    const old = fakeSqlty("0.2.2");
    const found = await findServer(settings([old, fakeSqlty(MINIMUM_VERSION)]), undefined);
    assert.ok("server" in found, JSON.stringify(found));
    assert.equal(found.server.version, MINIMUM_VERSION);
    assert.notEqual(found.server.command, old);
    assert.deepEqual(found.server.args, ["server"]);
  });

  test("rejects a sqlty older than the minimum, naming it", async () => {
    const old = fakeSqlty("0.2.2");
    const path = process.env.PATH;
    process.env.PATH = "";
    try {
      const found = await findServer(settings([old, join(tmpdir(), "missing")]), undefined);
      assert.ok("error" in found, JSON.stringify(found));
      assert.equal(
        found.error,
        `SQLTy: the extension needs sqlty ${MINIMUM_VERSION} or newer, found 0.2.2 (${old}, from sqlty.path). ` +
          `Upgrade it: \`uv add --dev 'sqlty>=${MINIMUM_VERSION}'\` or \`pip install -U sqlty\`.`,
      );
    } finally {
      process.env.PATH = path;
    }
  });
});

function fakeSqlty(version: string): string {
  const path = join(mkdtempSync(join(tmpdir(), "sqlty-")), "sqlty");
  writeFileSync(path, `#!/bin/sh\necho "sqlty ${version}"\n`);
  chmodSync(path, 0o755);
  return path;
}

async function codeActions(
  uri: vscode.Uri,
  range: vscode.Range,
  kind: string,
): Promise<vscode.CodeAction[]> {
  let actions: vscode.CodeAction[] = [];
  for (let attempt = 0; attempt < 50; attempt++) {
    try {
      actions = await vscode.commands.executeCommand<vscode.CodeAction[]>(
        "vscode.executeCodeActionProvider",
        uri,
        range,
        kind,
      );
    } catch (error) {
      if (!(error instanceof Error && error.name === "Canceled")) {
        throw error;
      }
    }
    if (actions.some((action) => action.kind?.value.startsWith(kind))) {
      return actions;
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return actions;
}

async function untilText(
  command: string,
  document: vscode.TextDocument,
  done: (text: string) => boolean,
): Promise<string> {
  for (let attempt = 0; attempt < 50 && !done(document.getText()); attempt++) {
    await vscode.commands.executeCommand(command);
  }
  return document.getText();
}

async function diagnostics(
  uri: vscode.Uri,
  done: (found: vscode.Diagnostic[]) => boolean,
): Promise<vscode.Diagnostic[]> {
  for (let attempt = 0; attempt < 300; attempt++) {
    const found = vscode.languages.getDiagnostics(uri);
    if (done(found)) {
      return found;
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(
    `diagnostics of ${uri.toString()}: ${JSON.stringify(vscode.languages.getDiagnostics(uri))}`,
  );
}
