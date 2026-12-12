import * as vscode from "vscode";

export type Tokens = { version: number; data: number[] };
export type Legend = { tokenTypes: string[]; tokenModifiers: string[] };

type Style = { foreground?: string; fontStyle?: string };
type Rule = { scope?: string | string[]; settings?: Style };
type Theme = { semantic: Record<string, string | Style>; rules: Rule[] };
type ThemeFile = {
  include?: string;
  semanticTokenColors?: Theme["semantic"];
  tokenColors?: Rule[];
};

const SCOPES: Record<string, string[]> = {
  comment: ["comment"],
  string: ["string"],
  keyword: ["keyword.control"],
  number: ["constant.numeric"],
  operator: ["keyword.operator"],
  namespace: ["entity.name.namespace"],
  type: ["entity.name.type", "support.type"],
  class: ["entity.name.type.class", "support.class"],
  interface: ["entity.name.type.interface"],
  function: ["entity.name.function", "support.function"],
  variable: ["variable.other.readwrite", "entity.name.variable"],
  parameter: ["variable.parameter"],
  property: ["variable.other.property"],
  enumMember: ["variable.other.enummember"],
  "type.defaultLibrary": ["support.type"],
  "class.defaultLibrary": ["support.class"],
  "function.defaultLibrary": ["support.function"],
  "variable.defaultLibrary": ["support.variable"],
  "property.defaultLibrary": ["support.variable.property"],
};

export function decode(data: number[], legend: Legend): [vscode.Range, string[]][] {
  const found: [vscode.Range, string[]][] = [];
  let line = 0;
  let character = 0;
  for (let at = 0; at + 4 < data.length; at += 5) {
    const [lines, start, length, type, bits] = data.slice(at, at + 5);
    line += lines;
    character = lines === 0 ? character + start : start;
    const modifiers = legend.tokenModifiers.filter((_, bit) => bits & (1 << bit));
    const keys = modifiers.map((modifier) => `${legend.tokenTypes[type]}.${modifier}`);
    found.push([
      new vscode.Range(line, character, line, character + length),
      [...keys, legend.tokenTypes[type]],
    ]);
  }
  return found;
}

export function styleOf(theme: Theme, keys: string[]): Style {
  for (const key of keys) {
    const semantic = theme.semantic[key];
    if (semantic !== undefined) {
      return typeof semantic === "string" ? { foreground: semantic } : semantic;
    }
  }
  const scopes = keys.flatMap((key) => SCOPES[key] ?? []);
  for (const scope of scopes) {
    const style = textMate(theme.rules, scope);
    if (style.foreground !== undefined) {
      return style;
    }
  }
  return {};
}

function textMate(rules: Rule[], scope: string): Style {
  let best = -1;
  let style: Style = {};
  for (const rule of rules) {
    const selectors = [rule.scope ?? ""].flat().flatMap((selector) => selector.split(","));
    for (const selector of selectors.map((selector) => selector.trim())) {
      const matches = scope === selector || scope.startsWith(`${selector}.`);
      if (matches && selector.length >= best && rule.settings?.foreground !== undefined) {
        best = selector.length;
        style = rule.settings;
      }
    }
  }
  return style;
}

export function parse(text: string): ThemeFile {
  const bare = text
    .replace(/("(?:[^"\\]|\\.)*")|\/\/[^\n]*|\/\*[\s\S]*?\*\//g, (_, string) => string ?? "")
    .replace(/,(\s*[}\]])/g, "$1");
  return JSON.parse(bare) as ThemeFile;
}

async function load(uri: vscode.Uri): Promise<Theme> {
  const file = parse(new TextDecoder().decode(await vscode.workspace.fs.readFile(uri)));
  const base: Theme = file.include
    ? await load(vscode.Uri.joinPath(uri, "..", file.include))
    : { semantic: {}, rules: [] };
  return {
    semantic: { ...base.semantic, ...file.semanticTokenColors },
    rules: [...base.rules, ...(file.tokenColors ?? [])],
  };
}

const EMPTY: Theme = { semantic: {}, rules: [] };
const STYLE = [
  "editor.semanticTokenColorCustomizations",
  "editor.tokenColorCustomizations",
  "sqlty.highlighting.enable",
];

type Customized<T> = T & Record<string, T | undefined>;

async function activeTheme(): Promise<Theme> {
  const name = vscode.workspace.getConfiguration("workbench").get<string>("colorTheme");
  const contribution = vscode.extensions.all
    .flatMap((extension) =>
      (
        (extension.packageJSON.contributes?.themes ?? []) as {
          id?: string;
          label?: string;
          path: string;
        }[]
      ).map((theme) => ({
        ...theme,
        uri: vscode.Uri.joinPath(extension.extensionUri, theme.path),
      })),
    )
    .find((theme) => theme.id === name || theme.label === name);
  const theme = contribution ? await load(contribution.uri).catch(() => EMPTY) : EMPTY;
  const editor = vscode.workspace.getConfiguration("editor");
  const semantic = editor.get<Customized<{ rules?: Theme["semantic"] }>>(
    "semanticTokenColorCustomizations",
  );
  const textMate = editor.get<Customized<{ textMateRules?: Rule[] }>>("tokenColorCustomizations");
  const own = `[${name}]`;
  return {
    semantic: { ...theme.semantic, ...semantic?.rules, ...semantic?.[own]?.rules },
    rules: [
      ...theme.rules,
      ...(textMate?.textMateRules ?? []),
      ...(textMate?.[own]?.textMateRules ?? []),
    ],
  };
}

export class Painter implements vscode.Disposable {
  private theme: Promise<Theme> | undefined;
  private readonly kinds = new Map<string, vscode.TextEditorDecorationType>();
  private readonly painted = new Map<string, [Tokens | null, Legend]>();
  private readonly listeners = [
    vscode.window.onDidChangeActiveColorTheme(() => this.refresh()),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (STYLE.some((section) => event.affectsConfiguration(section))) {
        this.refresh();
      }
    }),
  ];

  async paint(editor: vscode.TextEditor, tokens: Tokens | null, legend: Legend): Promise<void> {
    if (tokens !== null && tokens.version !== editor.document.version) {
      return;
    }
    const uri = editor.document.uri;
    this.painted.set(uri.toString(), [tokens, legend]);
    const enabled = vscode.workspace
      .getConfiguration("sqlty", uri)
      .get<boolean>("highlighting.enable", true);
    const theme = await (this.theme ??= activeTheme());
    const ranges = new Map<string, vscode.Range[]>();
    for (const [range, keys] of decode((enabled && tokens?.data) || [], legend)) {
      const style = JSON.stringify(styleOf(theme, keys));
      ranges.set(style, [...(ranges.get(style) ?? []), range]);
    }
    for (const style of ranges.keys()) {
      if (!this.kinds.has(style)) {
        const { foreground, fontStyle = "" } = JSON.parse(style) as Style;
        this.kinds.set(
          style,
          vscode.window.createTextEditorDecorationType({
            color: foreground,
            fontStyle: fontStyle.includes("italic") ? "italic" : undefined,
            fontWeight: fontStyle.includes("bold") ? "bold" : undefined,
            textDecoration: fontStyle.includes("strikethrough") ? "line-through" : undefined,
          }),
        );
      }
    }
    for (const [style, kind] of this.kinds) {
      editor.setDecorations(kind, ranges.get(style) ?? []);
    }
  }

  clear(): void {
    this.reset();
    this.painted.clear();
  }

  dispose(): void {
    this.clear();
    this.listeners.forEach((listener) => listener.dispose());
  }

  private reset(): void {
    this.kinds.forEach((kind) => kind.dispose());
    this.kinds.clear();
    this.theme = undefined;
  }

  private refresh(): void {
    this.reset();
    for (const editor of vscode.window.visibleTextEditors) {
      const painted = this.painted.get(editor.document.uri.toString());
      if (painted !== undefined) {
        void this.paint(editor, ...painted);
      }
    }
  }
}
