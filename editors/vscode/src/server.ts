import { execFile } from "node:child_process";
import { homedir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";

const run = promisify(execFile);

export const MINIMUM_VERSION = "0.3.0";

export const COMPLETION_VERSION = "0.4.0";

export const SOURCE_ACTIONS_VERSION = "0.6.0";

export const HIGHLIGHTING_VERSION = "0.9.1";

export type Settings = {
  path: string[];
  interpreter: string[];
  breaking: { against: string; direction: "both" | "forward" | "backward" };
  completion: { enable: boolean };
  highlighting: { enable: boolean };
  typescript: { targets: { tag: string }[] };
};

export type Server = {
  command: string;
  args: string[];
  origin: string;
  version: string;
};

export type Found = { server: Server } | { error: string };

export async function findServer(
  settings: Settings,
  interpreter: string[] | undefined,
): Promise<Found> {
  const candidates = settings.path.map((path) => ({
    command: expandHome(path),
    args: [] as string[],
    origin: "sqlty.path",
  }));
  if (interpreter !== undefined && interpreter.length > 0) {
    const [command, ...args] = interpreter;
    candidates.push({ command, args: [...args, "-m", "sqlty"], origin: "interpreter" });
  }
  candidates.push({ command: "sqlty", args: [], origin: "PATH" });
  const tooOld: string[] = [];
  for (const candidate of candidates) {
    const version = await versionOf(candidate.command, candidate.args);
    if (version === undefined) {
      continue;
    }
    const server = { ...candidate, args: [...candidate.args, "server"], version };
    if (compareVersions(version, MINIMUM_VERSION) >= 0) {
      return { server };
    }
    tooOld.push(`${version} (${server.command}, from ${server.origin})`);
  }
  if (tooOld.length > 0) {
    const found = tooOld.join(", ");
    return {
      error: `SQLTy: the extension needs sqlty ${MINIMUM_VERSION} or newer, found ${found}. Upgrade it: \`uv add --dev 'sqlty>=${MINIMUM_VERSION}'\` or \`pip install -U sqlty\`.`,
    };
  }
  return {
    error: "SQLTy: no sqlty found. Install sqlty in the selected interpreter, or set sqlty.path.",
  };
}

export function compareVersions(a: string, b: string): number {
  const left = release(a);
  const right = release(b);
  for (let index = 0; index < Math.max(left.length, right.length); index++) {
    const difference = (left[index] ?? 0) - (right[index] ?? 0);
    if (difference !== 0) {
      return Math.sign(difference);
    }
  }
  return 0;
}

function release(version: string): number[] {
  return (/^\d+(\.\d+)*/.exec(version)?.[0] ?? "0").split(".").map(Number);
}

async function versionOf(command: string, args: string[]): Promise<string | undefined> {
  try {
    const { stdout } = await run(command, [...args, "--version"], { timeout: 30_000 });
    return /^sqlty (\d\S*)/m.exec(stdout)?.[1];
  } catch {
    return undefined;
  }
}

function expandHome(path: string): string {
  return path === "~" || path.startsWith("~/") ? join(homedir(), path.slice(1)) : path;
}

export function completionNotice(
  settings: Settings,
  advertised: boolean,
  version: string,
): string | undefined {
  if (!settings.completion.enable || advertised) {
    return undefined;
  }
  return `SQLTy: completion needs sqlty ${COMPLETION_VERSION} or newer, found ${version}. Upgrade it: \`uv add --dev 'sqlty>=${COMPLETION_VERSION}'\` or \`pip install -U sqlty\`, or set sqlty.completion.enable to false.`;
}

export function highlighting(settings: Settings, version: string) {
  const enable =
    settings.highlighting.enable && compareVersions(version, HIGHLIGHTING_VERSION) >= 0;
  return { enable, languages: ["sql"] };
}
