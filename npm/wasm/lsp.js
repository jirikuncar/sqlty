const KINDS = ["Text", "Method", "Function", "Constructor", "Field", "Variable", "Class", "Interface", "Module", "Property", "Unit", "Value", "Enum", "Keyword", "Snippet", "Color", "File", "Reference", "Folder", "EnumMember", "Constant", "Struct", "Event", "Operator", "TypeParameter"];
const SEVERITIES = ["Error", "Warning", "Information", "Hint"];
const SNIPPET = 2;

export function offsetAt(text, { line, character }) {
  let start = 0;
  for (let at = 0; at < line && start >= 0; at++) start = text.indexOf("\n", start) + 1 || -1;
  return start < 0 ? text.length : Math.min(start + character, text.length);
}

const label = (item) => (item.labelDetails ? { label: item.label, ...item.labelDetails } : item.label);
const markdown = (content) => (typeof content === "string" ? content : content?.value);
const edits = (action) => action.edit.documentChanges.flatMap((change) => change.edits);

export function vscode(api) {
  const position = ({ line, character }) => new api.Position(line, character);
  const range = ({ start, end }) => new api.Range(position(start), position(end));
  return {
    range,
    completion: (list) =>
      list.items.map((item) => {
        const created = new api.CompletionItem(label(item), api.CompletionItemKind[KINDS[item.kind - 1]]);
        const { newText } = item.textEdit;
        created.insertText = item.insertTextFormat === SNIPPET ? new api.SnippetString(newText) : newText;
        created.range = range(item.textEdit.range);
        created.detail = item.detail;
        created.documentation = item.documentation && new api.MarkdownString(markdown(item.documentation));
        created.sortText = item.sortText;
        return created;
      }),
    hover: (hover) => new api.Hover(new api.MarkdownString(markdown(hover.contents)), range(hover.range)),
    signatureHelp: (help) => {
      const created = new api.SignatureHelp();
      created.signatures = help.signatures.map((found) => {
        const signature = new api.SignatureInformation(found.label, new api.MarkdownString(markdown(found.documentation)));
        signature.parameters = found.parameters.map((parameter) => new api.ParameterInformation(parameter.label));
        return signature;
      });
      created.activeSignature = help.activeSignature;
      created.activeParameter = help.activeParameter;
      return created;
    },
    location: (location) => new api.Location(api.Uri.parse(location.uri), range(location.range)),
    diagnostic: (found) => {
      const created = new api.Diagnostic(range(found.range), found.message, api.DiagnosticSeverity[SEVERITIES[found.severity - 1]]);
      created.source = found.source;
      created.code = { value: found.code, target: api.Uri.parse(found.codeDescription.href) };
      created.tags = found.tags;
      created.relatedInformation = found.relatedInformation?.map(
        (related) => new api.DiagnosticRelatedInformation(new api.Location(api.Uri.parse(related.location.uri), range(related.location.range)), related.message),
      );
      return created;
    },
    action: (action, uri, diagnostics) => {
      const created = new api.CodeAction(action.title, api.CodeActionKind.QuickFix);
      created.diagnostics = diagnostics;
      created.isPreferred = action.isPreferred;
      created.edit = new api.WorkspaceEdit();
      for (const edit of edits(action)) created.edit.replace(uri, range(edit.range), edit.newText);
      return created;
    },
  };
}

export function monaco(api) {
  const range = ({ start, end }) => new api.Range(start.line + 1, start.character + 1, end.line + 1, end.character + 1);
  const severity = { 1: api.MarkerSeverity.Error, 2: api.MarkerSeverity.Warning, 3: api.MarkerSeverity.Info, 4: api.MarkerSeverity.Hint };
  const kinds = api.languages.CompletionItemKind;
  return {
    range,
    completion: (list) => ({
      incomplete: list.isIncomplete,
      suggestions: list.items.map((item) => ({
        label: label(item),
        kind: kinds[KINDS[item.kind - 1]],
        detail: item.detail,
        documentation: item.documentation && { value: markdown(item.documentation) },
        insertText: item.textEdit.newText,
        insertTextRules: item.insertTextFormat === SNIPPET ? api.languages.CompletionItemInsertTextRule.InsertAsSnippet : undefined,
        sortText: item.sortText,
        range: range(item.textEdit.range),
      })),
    }),
    hover: (hover) => ({ range: range(hover.range), contents: [{ value: markdown(hover.contents) }] }),
    signatureHelp: (help) => ({
      value: {
        signatures: help.signatures.map((found) => ({ ...found, documentation: { value: markdown(found.documentation) } })),
        activeSignature: help.activeSignature,
        activeParameter: help.activeParameter,
      },
      dispose() {},
    }),
    location: (location) => ({ uri: api.Uri.parse(location.uri), range: range(location.range) }),
    marker: (found) => {
      const { startLineNumber, startColumn, endLineNumber, endColumn } = range(found.range);
      return {
        startLineNumber,
        startColumn,
        endLineNumber,
        endColumn,
        message: found.message,
        severity: severity[found.severity],
        source: found.source,
        code: { value: found.code, target: api.Uri.parse(found.codeDescription.href) },
        tags: found.tags,
        relatedInformation: found.relatedInformation?.map((related) => ({
          resource: api.Uri.parse(related.location.uri),
          message: related.message,
          ...range(related.location.range),
        })),
      };
    },
    action: (action, model, markers) => ({
      title: action.title,
      kind: action.kind,
      diagnostics: markers,
      isPreferred: action.isPreferred,
      edit: {
        edits: edits(action).map((edit) => ({
          resource: model.uri,
          versionId: model.getVersionId(),
          textEdit: { range: range(edit.range), text: edit.newText },
        })),
      },
    }),
  };
}
