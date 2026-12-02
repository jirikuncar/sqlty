import * as vscode from "vscode";

export type Engine = (request: Record<string, unknown>) => any;

export type Table = Record<string, unknown>;

export type Project =
  | { settings: Table; schema: string; schemaFiles: [string, number][] }
  | { error: string };

export async function project(engine: Engine, file: vscode.Uri): Promise<Project> {
  const directory = parent(file);
  const files: Record<string, string | null> = {};
  for (;;) {
    const answer = engine({ op: "project", path: directory.path, files, file: file.path });
    if (answer === null || "warning" in answer) {
      return { settings: {}, schema: "", schemaFiles: [] };
    }
    if ("error" in answer) {
      return { error: answer.error };
    }
    if ("need" in answer) {
      files[answer.need] = await readText(directory.with({ path: answer.need }));
      continue;
    }
    const table = answer.config as Table;
    const base = parent(directory.with({ path: answer.file }));
    return { settings: table, ...(await readSchemas(schemasOf(table, base))) };
  }
}

type Schemas = { base: vscode.Uri; entries: string[] };

async function readText(uri: vscode.Uri): Promise<string | null> {
  try {
    return new TextDecoder().decode(await vscode.workspace.fs.readFile(uri));
  } catch {
    return null;
  }
}

function schemasOf(table: Table, base: vscode.Uri): Schemas | undefined {
  const schema = table.schema;
  if (typeof schema === "string") {
    return { base, entries: [schema] };
  }
  return Array.isArray(schema) ? { base, entries: schema as string[] } : undefined;
}

async function readSchemas(
  schemas: Schemas | undefined,
): Promise<{ schema: string; schemaFiles: [string, number][] }> {
  if (schemas === undefined) {
    return { schema: "", schemaFiles: [] };
  }
  const files = new Map<string, vscode.Uri>();
  for (const entry of schemas.entries) {
    for (const uri of await expand(schemas.base, entry)) {
      files.set(uri.toString(), uri);
    }
  }
  const uris = [...files.values()];
  const texts = await Promise.all(uris.map(readText));
  const schemaFiles: [string, number][] = [];
  let schema = "";
  texts.forEach((text, at) => {
    if (text !== null) {
      schema += schemaFiles.length ? "\n" : "";
      schemaFiles.push([uris[at].toString(), schema.length]);
      schema += text;
    }
  });
  return { schema, schemaFiles };
}

async function expand(base: vscode.Uri, entry: string): Promise<vscode.Uri[]> {
  if (/[*?[]/.test(entry)) {
    const found = await vscode.workspace.findFiles(new vscode.RelativePattern(base, entry));
    return found.sort(byPath);
  }
  const uri = vscode.Uri.joinPath(base, entry);
  try {
    if ((await vscode.workspace.fs.stat(uri)).type & vscode.FileType.Directory) {
      return (await sqlFiles(uri)).sort(byPath);
    }
  } catch {
    return [];
  }
  return [uri];
}

async function sqlFiles(directory: vscode.Uri): Promise<vscode.Uri[]> {
  const found: vscode.Uri[] = [];
  for (const [name, type] of await vscode.workspace.fs.readDirectory(directory)) {
    const uri = vscode.Uri.joinPath(directory, name);
    if (type & vscode.FileType.Directory) {
      found.push(...(await sqlFiles(uri)));
    } else if (name.endsWith(".sql")) {
      found.push(uri);
    }
  }
  return found;
}

function byPath(a: vscode.Uri, b: vscode.Uri): number {
  return a.path < b.path ? -1 : a.path > b.path ? 1 : 0;
}

function parent(uri: vscode.Uri): vscode.Uri {
  return vscode.Uri.joinPath(uri, "..");
}
