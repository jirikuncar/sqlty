import type { Engine } from "@sqlty/wasm";
import * as vscode from "vscode";

export type { Engine };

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
    const table = answer.config;
    const base = parent(directory.with({ path: answer.file }));
    return { settings: table, ...(await readSchemas(engine, schemasOf(table, base))) };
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
  const schema = table.schema ?? table.migrations;
  if (typeof schema === "string") {
    return { base, entries: [schema] };
  }
  return Array.isArray(schema) ? { base, entries: schema as string[] } : undefined;
}

async function readSchemas(
  engine: Engine,
  schemas: Schemas | undefined,
): Promise<{ schema: string; schemaFiles: [string, number][] }> {
  if (schemas === undefined) {
    return { schema: "", schemaFiles: [] };
  }
  const uris = (await expanded(engine, schemas)).map((path) =>
    vscode.Uri.joinPath(schemas.base.with({ path: "/" }), path),
  );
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

async function expanded(engine: Engine, { base, entries }: Schemas): Promise<string[]> {
  const listings: Record<string, [string, boolean][] | null> = {};
  for (;;) {
    const answer = engine({ op: "schema", path: base.path, entries, listings });
    if (!("need" in answer)) {
      return answer.files;
    }
    listings[answer.need] = await listing(base.with({ path: answer.need }));
  }
}

async function listing(directory: vscode.Uri): Promise<[string, boolean][] | null> {
  try {
    const entries = await vscode.workspace.fs.readDirectory(directory);
    return entries.map(([name, type]) => [name, (type & vscode.FileType.Directory) !== 0]);
  } catch {
    return null;
  }
}

function parent(uri: vscode.Uri): vscode.Uri {
  return vscode.Uri.joinPath(uri, "..");
}
