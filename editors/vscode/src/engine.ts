import { type Request } from "@sqlty/wasm";
import { load } from "@sqlty/wasm/engine";
import * as vscode from "vscode";

import { type Engine, type Project, project } from "./web/config";

const SELECTOR: vscode.DocumentSelector = { language: "python" };

/**
 * The engine compiled to WebAssembly, run in the extension host instead of `sqlty server`:
 * diagnostics, completion, hover and signature help, as the docs playground has them. It runs no process and
 * no code of the workspace, so VS Code for the Web and Restricted Mode get it.
 */
export async function startEngine(
  extension: vscode.Uri,
  output: vscode.LogOutputChannel,
): Promise<vscode.Disposable> {
  const diagnostics = vscode.languages.createDiagnosticCollection("sqlty");
  const fixes = new WeakMap<vscode.Diagnostic, Edit[]>();
  const engine = await loadEngine(extension);

  const projects = new Map<string, Promise<Project>>();
  const projectOf = (document: vscode.TextDocument): Promise<Project> => {
    const directory = vscode.Uri.joinPath(document.uri, "..");
    const key = directory.toString();
    if (!projects.has(key)) {
      projects.set(key, project(engine, directory));
    }
    return projects.get(key)!;
  };
  const ask = async (document: vscode.TextDocument, request: Record<string, unknown>) => {
    const found = await projectOf(document);
    if ("error" in found) {
      output.error(found.error);
      return undefined;
    }
    const answer = engine({
      ...request,
      source: document.getText(),
      schema: found.schema,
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
    const answer = await ask(document, { op: "analyze" });
    diagnostics.set(
      document.uri,
      (answer?.diagnostics ?? []).map((found: Found) => {
        const created = diagnostic(document, found);
        fixes.set(created, found.fix);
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
          const answer = await ask(document, { op: "complete", offset });
          if (answer == null) {
            return undefined;
          }
          const range = new vscode.Range(
            document.positionAt(answer.start),
            document.positionAt(answer.end),
          );
          return answer.items.map((item: Candidate, index: number) => {
            const completion = new vscode.CompletionItem(item.label, KINDS[item.kind]);
            if (item.kind === "function") {
              completion.insertText = `${item.label}(`;
            }
            if (item.kind === "keyword" && item.detail) {
              completion.insertText = new vscode.SnippetString(item.detail);
            } else {
              completion.detail = item.detail;
            }
            completion.range = range;
            completion.sortText = String(index).padStart(4, "0");
            return completion;
          });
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
            const edits = fixes.get(found) ?? [];
            if (edits.length === 0) {
              return [];
            }
            const action = new vscode.CodeAction(
              `Fix ${(found.code as { value: string }).value}`,
              vscode.CodeActionKind.QuickFix,
            );
            action.diagnostics = [found];
            action.edit = new vscode.WorkspaceEdit();
            for (const edit of edits) {
              const range = new vscode.Range(
                document.positionAt(edit.start),
                document.positionAt(edit.end),
              );
              action.edit.replace(document.uri, range, edit.replacement);
            }
            return [action];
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
            ? await ask(document, { op: "analyze" })
            : undefined;
          const formatted = kinds.includes(FORMAT)
            ? await ask(document, { op: "format" })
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
        const answer = await ask(document, { op: "hover", offset: document.offsetAt(position) });
        if (answer == null) {
          return undefined;
        }
        return new vscode.Hover(
          new vscode.MarkdownString(answer.contents),
          new vscode.Range(document.positionAt(answer.start), document.positionAt(answer.end)),
        );
      },
    }),
    vscode.languages.registerSignatureHelpProvider(
      SELECTOR,
      {
        async provideSignatureHelp(document, position) {
          const answer = await ask(document, {
            op: "signature",
            offset: document.offsetAt(position),
          });
          if (answer == null) {
            return undefined;
          }
          const help = new vscode.SignatureHelp();
          help.signatures = answer.signatures.map((found: Signature) => {
            const signature = new vscode.SignatureInformation(
              found.label,
              new vscode.MarkdownString(`[Documentation](${found.url})`),
            );
            signature.parameters = found.parameters.map(
              (label) => new vscode.ParameterInformation(label),
            );
            return signature;
          });
          help.activeSignature = answer.active_signature;
          help.activeParameter = answer.active_parameter;
          return help;
        },
      },
      { triggerCharacters: ["(", ","], retriggerCharacters: [","] },
    ),
  ];
  checkAll();
  return vscode.Disposable.from(...subscriptions);
}

const FORMAT = "source.format.sqlty";

/** The whole-file actions of `sqlty server`, as the title and the answer key of the engine. */
const WHOLE_FILE: Record<string, [string, string]> = {
  "source.fixAll.sqlty": ["sqlty: fix all", "fixed"],
  [FORMAT]: ["sqlty: format", "formatted"],
  "source.rewrite.sqlty": ["sqlty: rewrite", "rewritten"],
  "source.strip.sqlty": ["sqlty: strip", "stripped"],
};

type Edit = { start: number; end: number; replacement: string };
type Signature = { label: string; url: string; parameters: [number, number][] };
type Found = {
  rule: string;
  message: string;
  severity: string;
  start: number;
  end: number;
  fix: Edit[];
  related?: { start: number; end: number; message: string }[];
};
type Candidate = { label: string; kind: string; detail: string };

const KINDS: Record<string, vscode.CompletionItemKind> = {
  table: vscode.CompletionItemKind.Class,
  view: vscode.CompletionItemKind.Interface,
  cte: vscode.CompletionItemKind.Variable,
  column: vscode.CompletionItemKind.Field,
  join: vscode.CompletionItemKind.Snippet,
  function: vscode.CompletionItemKind.Function,
  keyword: vscode.CompletionItemKind.Keyword,
  result: vscode.CompletionItemKind.Field,
  value: vscode.CompletionItemKind.EnumMember,
};

function diagnostic(document: vscode.TextDocument, found: Found): vscode.Diagnostic {
  const range = new vscode.Range(document.positionAt(found.start), document.positionAt(found.end));
  const severity =
    found.severity === "error"
      ? vscode.DiagnosticSeverity.Error
      : vscode.DiagnosticSeverity.Warning;
  const diagnostic = new vscode.Diagnostic(range, found.message, severity);
  diagnostic.source = "sqlty";
  diagnostic.relatedInformation = found.related?.map(
    (related) =>
      new vscode.DiagnosticRelatedInformation(
        new vscode.Location(
          document.uri,
          new vscode.Range(document.positionAt(related.start), document.positionAt(related.end)),
        ),
        related.message,
      ),
  );
  diagnostic.code = {
    value: found.rule,
    target: vscode.Uri.parse(`https://sqlty.kuncar.dev/reference/rules/${found.rule}/`),
  };
  if (found.rule === "unused-cte") {
    diagnostic.tags = [vscode.DiagnosticTag.Unnecessary];
  }
  return diagnostic;
}

/** The engine of `@sqlty/wasm`, from the module the extension bundles. */
export async function loadEngine(extension: vscode.Uri): Promise<Engine> {
  const wasm = vscode.Uri.joinPath(extension, "dist", "sqlty_wasm.wasm");
  const ask = await load((await vscode.workspace.fs.readFile(wasm)) as BufferSource);
  return (request) => ask(request as Request);
}
