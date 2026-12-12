import { PythonExtension } from "@vscode/python-extension";
import * as vscode from "vscode";
import {
  CodeActionRequest,
  LanguageClient,
  type LanguageClientOptions,
  type ServerOptions,
} from "vscode-languageclient/node";

import { registerCommands } from "./commands";
import { loadEngine, type Started, startEngine } from "./engine";
import { type Legend, Painter, type Tokens } from "./paint";
import {
  completionNotice,
  findServer,
  highlighting,
  type Server,
  type Settings,
  SOURCE_ACTIONS_VERSION,
} from "./server";
import type { Engine } from "./web/config";
import { breakingAgainst, checkWorkspace, type Cli, contains, rules } from "./workspace";

const GLOB = "**/{pyproject.toml,sqlty.toml,Cargo.toml,*.sql}";

const SCRIPTS = ["typescript", "typescriptreact", "javascript", "javascriptreact"];

type Root = {
  folder: vscode.WorkspaceFolder | undefined;
  client?: LanguageClient;
  running?: Server;
  problem?: string;
};

let roots: Root[] = [];
let engine: Started | undefined;
let extension: vscode.Uri;
let output: vscode.LogOutputChannel | undefined;
let wasm: Promise<Engine> | undefined;
let queue: Promise<void> = Promise.resolve();
let pending: Promise<void> | undefined;
const painter = new Painter();

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  extension = context.extensionUri;
  output = vscode.window.createOutputChannel("sqlty", { log: true });
  const workspace = vscode.languages.createDiagnosticCollection("sqlty-workspace");
  context.subscriptions.push(
    output,
    workspace,
    vscode.commands.registerCommand("sqlty.restart", restart),
    vscode.commands.registerCommand("sqlty.checkWorkspace", () =>
      active().running ? checkWorkspace(cliOf, workspace, output!) : notRunning(),
    ),
    vscode.commands.registerCommand("sqlty.breakingAgainst", breakingAgainst),
    vscode.workspace.onDidOpenTextDocument((document) => workspace.delete(document.uri)),
    registerCommands({
      output,
      engine: () => (wasm ??= loadEngine(extension)),
      unsupported,
      describe,
      rules: async () => {
        const { running } = active();
        return running && vscode.workspace.isTrusted ? rules(cli(running)) : undefined;
      },
      sourceActions,
    }),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration("sqlty")) {
        void restart();
      }
    }),
    vscode.workspace.onDidChangeWorkspaceFolders(() => void restart()),
    vscode.workspace.onDidGrantWorkspaceTrust(() => void restart()),
    painter,
    vscode.window.onDidChangeActiveColorTheme(() => {
      painter.dispose();
      vscode.window.visibleTextEditors.forEach((editor) => void repaint(editor.document.uri));
    }),
    vscode.window.onDidChangeVisibleTextEditors((editors) =>
      editors.forEach((editor) => void repaint(editor.document.uri)),
    ),
  );
  const python = await pythonExtension();
  if (python !== undefined) {
    context.subscriptions.push(
      python.environments.onDidChangeActiveEnvironmentPath(() => void restart()),
    );
  }
  await restart();
}

export async function deactivate(): Promise<void> {
  await serialized(stop);
}

function restart(): Promise<void> {
  pending ??= serialized(async () => {
    pending = undefined;
    await stop();
    await start();
  });
  return pending;
}

function serialized(step: () => Promise<void>): Promise<void> {
  const next = queue.then(step);
  queue = next.catch(() => undefined);
  return next;
}

async function start(): Promise<void> {
  if (!vscode.workspace.isTrusted) {
    engine = await startEngine(extension, output!, painter);
    output?.info("Restricted Mode: the bundled engine checks until the workspace is trusted");
    return;
  }
  roots = outermost().map((folder) => ({ folder }));
  for (const root of roots) {
    await startIn(root);
  }
}

async function startIn(root: Root): Promise<void> {
  const settings = readSettings(root.folder);
  const interpreter =
    settings.interpreter.length > 0 ? settings.interpreter : await selected(root.folder);
  const found = await findServer(settings, interpreter);
  if ("error" in found) {
    root.problem = found.error;
    output?.error(found.error);
    void vscode.window.showErrorMessage(found.error);
    return;
  }
  const { server } = found;
  const command = [server.command, ...server.args].join(" ");
  output?.info(`Starting ${command} (sqlty ${server.version}, from ${server.origin})`);
  const serverOptions: ServerOptions = { command: server.command, args: server.args };
  const within = root.folder && { pattern: `${root.folder.uri.fsPath}/**/*` };
  const clientOptions: LanguageClientOptions = {
    documentSelector: [
      { scheme: "file", language: "python", ...within },
      { scheme: "file", language: "sql", ...within },
      ...SCRIPTS.map((language) => ({ scheme: "file", language, ...within })),
    ],
    workspaceFolder: root.folder,
    initializationOptions: {
      breaking: settings.breaking,
      completion: settings.completion,
      highlighting: highlighting(settings, server.version),
      typescript: settings.typescript,
    },
    outputChannel: output,
    middleware: {
      handleDiagnostics(uri, diagnostics, next) {
        next(uri, diagnostics);
        void repaint(uri);
      },
    },
    synchronize: {
      fileEvents: vscode.workspace.createFileSystemWatcher(
        root.folder === undefined ? GLOB : new vscode.RelativePattern(root.folder, GLOB),
      ),
    },
  };
  root.client = new LanguageClient("sqlty", "sqlty", serverOptions, clientOptions);
  await root.client.start();
  root.running = server;
  void vscode.commands.executeCommand("setContext", "sqlty.server", true);
  const advertised = root.client.initializeResult?.capabilities.completionProvider !== undefined;
  const notice = completionNotice(settings, advertised, server.version);
  if (notice !== undefined) {
    output?.warn(notice);
  }
}

async function stop(): Promise<void> {
  void vscode.commands.executeCommand("setContext", "sqlty.server", false);
  engine?.dispose();
  engine = undefined;
  const stopping = roots;
  roots = [];
  for (const { client } of stopping) {
    try {
      await client?.dispose();
    } catch (error) {
      output?.error(`Stopping sqlty server failed: ${error}`);
    }
  }
}

function readSettings(folder: vscode.WorkspaceFolder | undefined): Settings {
  const config = vscode.workspace.getConfiguration("sqlty", folder?.uri);
  return {
    path: config.get<string[]>("path", []),
    interpreter: config.get<string[]>("interpreter", []),
    breaking: {
      against: config.get<string>("breaking.against", ""),
      direction: config.get<Settings["breaking"]["direction"]>("breaking.direction", "both"),
    },
    completion: { enable: config.get<boolean>("completion.enable", true) },
    highlighting: { enable: config.get<boolean>("highlighting.enable", true) },
    typescript: { targets: config.get("typescript.targets", [{ tag: "sql" }]) },
  };
}

async function selected(folder: vscode.WorkspaceFolder | undefined): Promise<string[] | undefined> {
  const python = await pythonExtension();
  if (python === undefined) {
    return undefined;
  }
  const active = python.environments.getActiveEnvironmentPath(folder?.uri);
  const environment = await python.environments.resolveEnvironment(active);
  const executable = environment?.executable.uri?.fsPath;
  return executable === undefined ? undefined : [executable];
}

async function pythonExtension(): Promise<PythonExtension | undefined> {
  if (vscode.extensions.getExtension("ms-python.python") === undefined) {
    return undefined;
  }
  return PythonExtension.api();
}

function outermost(): (vscode.WorkspaceFolder | undefined)[] {
  const folders = vscode.workspace.workspaceFolders ?? [];
  const outer = folders.filter(
    (folder) => !folders.some((other) => other !== folder && contains(other, folder.uri)),
  );
  return outer.length > 0 ? outer : [undefined];
}

async function repaint(uri: vscode.Uri): Promise<void> {
  const client = rootOf(uri)?.client;
  const capabilities = client?.initializeResult?.capabilities;
  const method = capabilities?.experimental?.tokens;
  const editors = vscode.window.visibleTextEditors.filter(
    (editor) =>
      editor.document.uri.toString() === uri.toString() && editor.document.languageId !== "sql",
  );
  const legend = (capabilities?.semanticTokensProvider as { legend: Legend } | undefined)?.legend;
  if (
    client === undefined ||
    typeof method !== "string" ||
    legend === undefined ||
    editors.length === 0
  ) {
    return;
  }
  const tokens = await client.sendRequest<Tokens | null>(method, {
    textDocument: { uri: client.code2ProtocolConverter.asUri(uri) },
  });
  editors.forEach((editor) => void painter.paint(editor, tokens, legend));
}

function rootOf(uri: vscode.Uri | undefined): Root | undefined {
  return roots.find((root) => root.folder === undefined || (uri && contains(root.folder, uri)));
}

function active(): Root {
  return rootOf(vscode.window.activeTextEditor?.document.uri) ?? roots[0] ?? { folder: undefined };
}

function cliOf(folder: vscode.WorkspaceFolder): Cli | undefined {
  const running = rootOf(folder.uri)?.running;
  return running && cli(running);
}

function cli(server: Server): Cli {
  return { command: server.command, args: server.args.slice(0, -1) };
}

function notRunning(): void {
  void vscode.window.showErrorMessage(
    active().problem ?? "sqlty: sqlty server is not running; see the logs.",
  );
}

function unsupported(kind: string): string | undefined {
  if (engine !== undefined) {
    return undefined;
  }
  const { client, running, problem } = active();
  if (client === undefined || running === undefined) {
    return problem ?? "sqlty: sqlty server is not running; see the logs.";
  }
  const provider = client.initializeResult?.capabilities.codeActionProvider;
  const kinds = typeof provider === "object" ? (provider.codeActionKinds ?? []) : [];
  if (kinds.includes(kind)) {
    return undefined;
  }
  return `sqlty: ${kind} needs sqlty ${SOURCE_ACTIONS_VERSION} or newer, found ${running.version}. Upgrade it: \`uv add --dev 'sqlty>=${SOURCE_ACTIONS_VERSION}'\` or \`pip install -U sqlty\`.`;
}

async function sourceActions(
  document: vscode.TextDocument,
  kind: string,
): Promise<vscode.CodeAction[]> {
  if (engine !== undefined) {
    return engine.sourceActions(document, kind);
  }
  const client = active().client!;
  const actions = await client.sendRequest(CodeActionRequest.type, {
    textDocument: client.code2ProtocolConverter.asTextDocumentIdentifier(document),
    range: client.code2ProtocolConverter.asRange(new vscode.Range(0, 0, document.lineCount, 0)),
    context: { diagnostics: [], only: [kind] },
  });
  const converted = await client.protocol2CodeConverter.asCodeActionResult(actions ?? []);
  return converted.filter((found) => found instanceof vscode.CodeAction);
}

function describe(): string[] {
  if (engine !== undefined) {
    return ["Checks with: the bundled engine (Restricted Mode)"];
  }
  const { folder, client, running, problem } = active();
  if (running === undefined) {
    return [`Checks with: nothing (${problem ?? "sqlty server is not running"})`];
  }
  const settings = readSettings(folder);
  const provider = client?.initializeResult?.capabilities.codeActionProvider;
  const kinds = typeof provider === "object" ? (provider.codeActionKinds ?? []) : [];
  return [
    `Checks with: sqlty server ${running.version}`,
    `Command: ${[running.command, ...running.args].join(" ")}`,
    `Found in: ${running.origin}`,
    `sqlty.path: ${JSON.stringify(settings.path)}`,
    `sqlty.interpreter: ${JSON.stringify(settings.interpreter)}`,
    `sqlty.breaking: ${JSON.stringify(settings.breaking)}`,
    `sqlty.completion.enable: ${settings.completion.enable}`,
    `sqlty.highlighting.enable: ${settings.highlighting.enable}`,
    `Code actions: ${kinds.join(", ")}`,
    `Workspace folders: ${(vscode.workspace.workspaceFolders ?? []).map((folder) => folder.uri.fsPath).join(", ")}`,
  ];
}
