import * as vscode from "vscode";

import { registerCommands } from "./commands";
import { loadEngine, startEngine } from "./engine";

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  const output = vscode.window.createOutputChannel("sqlty", { log: true });
  let wasm: ReturnType<typeof loadEngine> | undefined;
  const started = await startEngine(context.extensionUri, output);
  context.subscriptions.push(
    output,
    started,
    registerCommands({
      output,
      engine: () => (wasm ??= loadEngine(context.extensionUri)),
      unsupported: () => undefined,
      describe: () => ["Checks with: the bundled engine (VS Code for the Web)"],
      rules: async () => undefined,
      sourceActions: started.sourceActions,
    }),
  );
  output.info("VS Code for the Web: the engine runs in the browser, without sqlty server");
}
