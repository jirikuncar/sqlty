import type { Failure } from "@sqlty/wasm";
import { load } from "@sqlty/wasm/engine";
import { type CodeAction, type LspDiagnostic, vscode as adapter } from "@sqlty/wasm/lsp";
import * as vscode from "vscode";

import { type Engine, type Project, project } from "./web/config";

const SELECTOR: vscode.DocumentSelector = { language: "python" };

export async function startEngine(
  extension: vscode.Uri,
  output: vscode.LogOutputChannel,
): Promise<vscode.Disposable> {
  const diagnostics = vscode.languages.createDiagnosticCollection("sqlty");
  const fixes = new WeakMap<vscode.Diagnostic, CodeAction | null>();
  const engine = await loadEngine(extension);
  const lsp = adapter(vscode);
  const legend = engine({ op: "legend" });

  const projects = new Map<string, Promise<Project>>();
  const projectOf = (document: vscode.TextDocument): Promise<Project> => {
    const directory = vscode.Uri.joinPath(document.uri, "..");
    const key = directory.toString();
    if (!projects.has(key)) {
      projects.set(key, project(engine, directory));
    }
    return projects.get(key)!;
  };
  const ask = async <T extends object | null>(
    document: vscode.TextDocument,
    run: (source: Source) => T | Failure,
  ): Promise<T | undefined> => {
    const found = await projectOf(document);
    if ("error" in found) {
      output.error(found.error);
      return undefined;
    }
    const answer = run({
      source: document.getText(),
      uri: document.uri.toString(),
      schema: found.schema,
      schema_files: found.schemaFiles,
      dialect: "postgres",
      settings: found.settings,
      base: found.base,
      file: document.uri.path,
    });
    if (answer !== null && "error" in answer) {
      output.error(answer.error);
      return undefined;
    }
    return answer;
  };

  const check = async (document: vscode.TextDocument) => {
    if (vscode.languages.match(SELECTOR, document) === 0) {
      return;
    }
    const analyzed = await ask(document, (source) => engine({ ...source, op: "analyze" }));
    const answer =
      analyzed &&
      (await ask(document, (source) =>
        engine({ ...source, op: "diagnostics", diagnostics: analyzed.diagnostics }),
      ));
    diagnostics.set(
      document.uri,
      (answer?.diagnostics ?? []).map((found: LspDiagnostic, at: number) => {
        const created = lsp.diagnostic(found);
        fixes.set(created, answer!.actions[at]);
        return created;
      }),
    );
  };
  const checkAll = () => vscode.workspace.textDocuments.forEach((document) => void check(document));

  const watcher = vscode.workspace.createFileSystemWatcher("**/*.{toml,sql}");
  const reload = () => {
    projects.clear();
    checkAll();
  };
  const subscriptions = [
    diagnostics,
    watcher,
    watcher.onDidChange(reload),
    watcher.onDidCreate(reload),
    watcher.onDidDelete(reload),
    vscode.workspace.onDidOpenTextDocument((document) => void check(document)),
    vscode.workspace.onDidChangeTextDocument((event) => void check(event.document)),
    vscode.workspace.onDidCloseTextDocument((document) => diagnostics.delete(document.uri)),
    vscode.languages.registerCompletionItemProvider(
      SELECTOR,
      {
        async provideCompletionItems(document, position) {
          const offset = document.offsetAt(position);
          const answer = await ask(document, (source) =>
            engine({ ...source, op: "complete", offset }),
          );
          return answer == null ? undefined : lsp.completion(answer);
        },
      },
      " ",
      ".",
      ",",
    ),
    vscode.languages.registerCodeActionsProvider(
      SELECTOR,
      {
        provideCodeActions(document, _range, context) {
          return context.diagnostics.flatMap((found) => {
            const action = fixes.get(found);
            return action ? [lsp.action(action, document.uri, [found])] : [];
          });
        },
      },
      { providedCodeActionKinds: [vscode.CodeActionKind.QuickFix] },
    ),
    vscode.languages.registerCodeActionsProvider(
      SELECTOR,
      {
        async provideCodeActions(document, _range, context) {
          const only = context.only;
          if (only === undefined) {
            return [];
          }
          const kinds = Object.keys(WHOLE_FILE).filter((kind) =>
            only.contains(vscode.CodeActionKind.Empty.append(kind)),
          );
          if (kinds.length === 0) {
            return [];
          }
          const analyzed = kinds.some((kind) => kind !== FORMAT)
            ? await ask(document, (source) => engine({ ...source, op: "analyze" }))
            : undefined;
          const formatted = kinds.includes(FORMAT)
            ? await ask(document, (source) => engine({ ...source, op: "format" }))
            : undefined;
          const answers = { ...analyzed, ...formatted };
          const text = document.getText();
          return kinds.flatMap((kind) => {
            const [title, key] = WHOLE_FILE[kind];
            const done = answers[key];
            if (typeof done !== "string" || done === text) {
              return [];
            }
            const action = new vscode.CodeAction(title, vscode.CodeActionKind.Empty.append(kind));
            action.edit = new vscode.WorkspaceEdit();
            const whole = new vscode.Range(
              document.positionAt(0),
              document.positionAt(text.length),
            );
            action.edit.replace(document.uri, whole, done);
            return [action];
          });
        },
      },
      {
        providedCodeActionKinds: Object.keys(WHOLE_FILE).map((kind) =>
          vscode.CodeActionKind.Empty.append(kind),
        ),
      },
    ),
    vscode.languages.registerHoverProvider(SELECTOR, {
      async provideHover(document, position) {
        const answer = await ask(document, (source) =>
          engine({ ...source, op: "hover", offset: document.offsetAt(position) }),
        );
        return answer == null ? undefined : lsp.hover(answer);
      },
    }),
    vscode.languages.registerSignatureHelpProvider(
      SELECTOR,
      {
        async provideSignatureHelp(document, position) {
          const offset = document.offsetAt(position);
          const answer = await ask(document, (source) =>
            engine({ ...source, op: "signature", offset }),
          );
          return answer == null ? undefined : lsp.signatureHelp(answer);
        },
      },
      { triggerCharacters: ["(", ","], retriggerCharacters: [","] },
    ),
    vscode.languages.registerDefinitionProvider(SELECTOR, {
      async provideDefinition(document, position) {
        const offset = document.offsetAt(position);
        const answer = await ask(document, (source) =>
          engine({ ...source, op: "definition", offset }),
        );
        return answer == null ? undefined : lsp.location(answer);
      },
    }),
    vscode.languages.registerDocumentSemanticTokensProvider(
      SELECTOR,
      {
        async provideDocumentSemanticTokens(document) {
          const answer = await ask(document, (source) => engine({ ...source, op: "tokens" }));
          return answer && new vscode.SemanticTokens(Uint32Array.from(answer.data));
        },
      },
      new vscode.SemanticTokensLegend(legend.tokenTypes, legend.tokenModifiers),
    ),
  ];
  checkAll();
  return vscode.Disposable.from(...subscriptions);
}

const FORMAT = "source.format.sqlty";

type Source = {
  source: string;
  uri: string;
  schema: string;
  schema_files: [string, number][];
  dialect: string;
  settings: Record<string, unknown>;
  base?: string;
  file: string;
};

const WHOLE_FILE: Record<string, [string, "fixed" | "formatted" | "rewritten" | "stripped"]> = {
  "source.fixAll.sqlty": ["sqlty: fix all", "fixed"],
  [FORMAT]: ["sqlty: format", "formatted"],
  "source.rewrite.sqlty": ["sqlty: rewrite", "rewritten"],
  "source.strip.sqlty": ["sqlty: strip", "stripped"],
};

export async function loadEngine(extension: vscode.Uri): Promise<Engine> {
  const wasm = vscode.Uri.joinPath(extension, "dist", "sqlty_wasm.wasm");
  return load((await vscode.workspace.fs.readFile(wasm)) as BufferSource);
}
