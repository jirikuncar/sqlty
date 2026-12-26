self.customTSWorkerFactory = (TypeScriptWorker, { typescript: ts }) => {
  const name = (node) => {
    while (ts.isParenthesizedExpression(node)) node = node.expression;
    if (ts.isIdentifier(node)) return node.text;
    if (node.kind === ts.SyntaxKind.ThisKeyword) return "this";
    if (ts.isPropertyAccessExpression(node) && !node.questionDotToken && ts.isIdentifier(node.name)) {
      const object = name(node.expression);
      return object && `${object}.${node.name.text}`;
    }
  };
  const target = (node) => {
    if (!ts.isCallExpression(node) || ts.isOptionalChain(node)) return name(node);
    const callee = name(node.expression);
    return callee && `${callee}()`;
  };
  const fragment = (node) => {
    while (ts.isParenthesizedExpression(node)) node = node.expression;
    if (ts.isTaggedTemplateExpression(node)) return name(node.tag);
    if (ts.isCallExpression(node) && !ts.isOptionalChain(node)) return name(node.expression);
  };
  const templates = (source) => {
    const file = ts.createSourceFile("queries.ts", source, ts.ScriptTarget.Latest);
    const found = [];
    const visit = (node) => {
      const tagged = ts.isTaggedTemplateExpression(node) && target(node.tag);
      if (tagged) {
        const { template, typeArguments } = node;
        const spans = ts.isNoSubstitutionTemplateLiteral(template) ? [] : template.templateSpans;
        const parts = [ts.isNoSubstitutionTemplateLiteral(template) ? template : template.head, ...spans.map((span) => span.literal)];
        found.push({
          name: tagged,
          tag: { start: node.tag.getStart(file), end: node.tag.end },
          typeArguments: typeArguments && {
            start: typeArguments.pos - 1,
            end: template.pos,
            inner: source.slice(typeArguments.pos, template.pos - 1),
          },
          quasis: parts.map((part) => ({ raw: part.rawText, start: part.getStart(file) + 1 })),
          expressions: spans.map(({ expression }) => ({ start: expression.getStart(file), end: expression.end, tag: fragment(expression) })),
        });
      }
      ts.forEachChild(node, visit);
    };
    visit(file);
    return found;
  };
  return class extends TypeScriptWorker {
    async templates(source) {
      return templates(source);
    }
  };
};
