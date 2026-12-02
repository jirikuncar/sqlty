/** A Language Server Protocol position: zero-based, `character` in UTF-16 code units. */
export type Position = { line: number; character: number };
export type Range = { start: Position; end: Position };
export type Location = { uri: string; range: Range };
export type Markup = { kind: "markdown" | "plaintext"; value: string };
export type TextEdit = { range: Range; newText: string };

export type CompletionList = {
  isIncomplete: boolean;
  items: {
    label: string;
    kind: number;
    labelDetails?: { description?: string };
    detail?: string;
    documentation?: Markup;
    sortText: string;
    /** `2` when `textEdit.newText` is a snippet. */
    insertTextFormat?: number;
    textEdit: TextEdit;
  }[];
};
export type Hover = { contents: Markup; range: Range };
export type SignatureHelp = {
  signatures: { label: string; documentation: Markup; parameters: { label: [number, number] }[] }[];
  activeSignature: number;
  /** Past the last parameter, the count of parameters, which Monaco and VS Code highlight none for. */
  activeParameter: number;
};
export type SemanticTokens = { data: number[] };
export type SemanticTokensLegend = { tokenTypes: string[]; tokenModifiers: string[] };
export type LspDiagnostic = {
  range: Range;
  severity: 1 | 2;
  code: string;
  codeDescription: { href: string };
  source: string;
  message: string;
  relatedInformation?: { location: Location; message: string }[];
  tags?: number[];
};
export type CodeAction = {
  title: string;
  kind: "quickfix";
  diagnostics: LspDiagnostic[];
  isPreferred: true;
  edit: { documentChanges: { textDocument: { uri: string; version: null }; edits: TextEdit[] }[] };
};

/** The UTF-16 offset of `position` in `text`. */
export function offsetAt(text: string, position: Position): number;

/** Turns engine answers into objects of the `vscode` API it is given. */
export function vscode(api: any): {
  range(range: Range): any;
  completion(list: CompletionList): any[];
  hover(hover: Hover): any;
  signatureHelp(help: SignatureHelp): any;
  location(location: Location): any;
  diagnostic(found: LspDiagnostic): any;
  /** The quick fix of `diagnostics` in the document `uri`. */
  action(action: CodeAction, uri: any, diagnostics: any[]): any;
};

/** Turns engine answers into objects of the Monaco API (`monaco`) it is given. */
export function monaco(api: any): {
  range(range: Range): any;
  completion(list: CompletionList): { incomplete: boolean; suggestions: any[] };
  hover(hover: Hover): any;
  signatureHelp(help: SignatureHelp): any;
  location(location: Location): any;
  marker(found: LspDiagnostic): any;
  /** The quick fix of `markers` in `model`. */
  action(action: CodeAction, model: any, markers: any[]): any;
};
