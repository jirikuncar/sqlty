import fs from "node:fs";
import path from "node:path";
import { load } from "@sqlty/wasm";
import { check, OPTIONS, settingsOf } from "./core.js";
import metadata from "./package.json" with { type: "json" };

const engine = await load();
const texts = new Map();

function read(file, mtimeMs) {
  const cached = texts.get(file);
  if (cached?.mtimeMs === mtimeMs) return cached.text;
  const text = fs.readFileSync(file, "utf8");
  texts.set(file, { mtimeMs, text });
  return text;
}

function text(file) {
  try {
    return read(file, fs.statSync(file).mtimeMs);
  } catch {
    return null;
  }
}

/** The `sqlty.toml` (or `pyproject.toml`) settings `file` reads, as `sqlty check` finds and routes them. */
function projectOf(file) {
  const files = {};
  for (;;) {
    const answer = engine({ op: "project", path: path.dirname(file), files, file });
    if (answer === null || "warning" in answer) return undefined;
    if (answer.error) throw new Error(`sqlty: ${answer.error}`);
    if (!answer.need) return { settings: answer.config, base: path.dirname(answer.file) };
    files[answer.need] = text(answer.need);
  }
}

function listing(directory) {
  try {
    return fs.readdirSync(directory, { withFileTypes: true }).map((entry) => [entry.name, entry.isDirectory()]);
  } catch {
    return null;
  }
}

/** The files `entries` name relative to `cwd`, as `sqlty check` expands them. */
function sqlFiles(entries, cwd) {
  const listings = {};
  for (;;) {
    const answer = engine({ op: "schema", path: cwd, entries, listings });
    if (answer.error) throw new Error(`sqlty: ${answer.error}`);
    if (!answer.need) return answer.files.map((file) => path.resolve(file));
    listings[answer.need] = listing(answer.need);
  }
}

/** The schema files of `options`, else of `project`: `key` names their version, `text()` reads them. */
function schemaOf(options, cwd, project) {
  const own = options.schema !== undefined || options.migrationsDir !== undefined;
  const paths = own
    ? [options.schema ?? []].flat().map((file) => path.resolve(cwd, file))
    : sqlFiles([project?.settings.schema ?? []].flat(), project?.base);
  if (options.migrationsDir) paths.push(...sqlFiles([options.migrationsDir], cwd));
  const files = [...new Set(paths)].map((file) => {
    if (!fs.existsSync(file)) throw new Error(`sqlty: Schema file not found: ${file}`);
    return [file, fs.statSync(file).mtimeMs];
  });
  return {
    key: files.length ? JSON.stringify(files) : undefined,
    text: () => files.map(([file, mtimeMs]) => read(file, mtimeMs)).join(";\n"),
  };
}

function tagName(node) {
  if (node.type === "Identifier") return node.name;
  if (node.type === "MemberExpression" && !node.computed) {
    const object = tagName(node.object);
    return object && `${object}.${node.property.name}`;
  }
  return node.type === "ThisExpression" ? "this" : undefined;
}

const VALUES = new Set(["CatchClause", "FunctionName", "Parameter", "Variable"]);

/** The one declaration of type `name`, `undefined` for a global such as `Date`, `null` for a merged one. */
function declaration(name, sourceCode) {
  for (let scope = sourceCode.getScope(name); scope; scope = scope.upper) {
    const defs = scope.set.get(name.name)?.defs.filter((def) => !VALUES.has(def.type));
    if (defs?.length) return defs.length === 1 ? defs[0].node : null;
  }
}

/**
 * The text of type `node` with the type aliases and interfaces of the file it names written
 * out, except the names in `kept`, comments blanked; `undefined` when it names a type this
 * file does not spell out, such as an import.
 */
function expand(node, sourceCode, text, kept, seen = new Set()) {
  if (node.type === "TSQualifiedName") return undefined;
  if (node.type === "TSTypeReference" && !node.typeArguments && node.typeName.type === "Identifier" && !kept.has(node.typeName.name)) {
    const declared = declaration(node.typeName, sourceCode);
    if (declared === null) return undefined;
    if (declared && !seen.has(declared)) {
      const alias = declared.type === "TSTypeAliasDeclaration";
      const plain = declared.type === "TSInterfaceDeclaration" && !declared.extends?.length && !declared.typeParameters;
      if (!alias && !plain) return undefined;
      const body = alias ? declared.typeAnnotation : declared.body;
      const inner = expand(body, sourceCode, text, kept, new Set(seen).add(declared));
      const grouped = node.parent.type === "TSArrayType" && /^TS(Union|Intersection)Type$/.test(body.type);
      return grouped && inner !== undefined ? `(${inner})` : inner;
    }
  }
  const children = (sourceCode.visitorKeys[node.type] ?? [])
    .flatMap((key) => node[key] ?? [])
    .sort((a, b) => a.range[0] - b.range[0]);
  let written = "";
  let at = node.range[0];
  for (const child of children) {
    const inner = expand(child, sourceCode, text, kept, seen);
    if (inner === undefined) return undefined;
    written += text.slice(at, child.range[0]) + inner;
    at = child.range[1];
  }
  return written + text.slice(at, node.range[1]);
}

/**
 * The values `node` may hold, each as `sent` in `core.js` takes it, by its TypeScript type;
 * `[]` without type information. A `const` bound to a literal is that literal. A member of no
 * value the plugin knows, such as `string`, `any` or an object, is left out.
 */
function membersOf(node, sourceCode) {
  const services = sourceCode.parserServices;
  if (!services?.program) return [];
  const checker = services.program.getTypeChecker();
  const bound = node.type === "Identifier" && constant(node, sourceCode);
  const init = bound && bound.node.id === bound.name ? bound.node.init : undefined;
  const literal = init && (init.type === "Literal" || (init.type === "UnaryExpression" && init.operator === "-" && init.argument.type === "Literal"));
  const type = checker.getTypeAtLocation(services.esTreeNodeToTSNodeMap.get(literal ? init : node));
  return (type.isUnion() ? type.types : [type]).flatMap((member) => {
    if (member.isStringLiteral()) return [{ string: member.value }];
    if (member.isNumberLiteral()) return [{ number: member.value }];
    if (typeof member.value?.base10Value === "string") return [{ bigint: `${member.value.negative ? "-" : ""}${member.value.base10Value}` }];
    const name = checker.typeToString(member);
    if (name === "true" || name === "false") return [{ boolean: name === "true" }];
    if (name === "null" || name === "undefined") return [{ [name]: true }];
    return name === "Date" ? [{ date: true }] : [];
  });
}

/** The one `const` declaration of the variable `name` refers to, if it is one. */
function constant(name, sourceCode) {
  for (let scope = sourceCode.getScope(name); scope; scope = scope.upper) {
    const defs = scope.set.get(name.name)?.defs;
    if (defs) return defs.length === 1 && defs[0].type === "Variable" && defs[0].parent.kind === "const" ? defs[0] : undefined;
  }
}

/** The source of `sourceCode` with its comments as spaces, so offsets stay. */
function uncommented(sourceCode) {
  let text = sourceCode.text;
  for (const { range: [start, end] } of sourceCode.getAllComments()) {
    text = text.slice(0, start) + " ".repeat(end - start) + text.slice(end);
  }
  return text;
}

const checkSql = {
  meta: {
    type: "problem",
    docs: {
      description: "Type-check SQL in tagged templates against a schema, with no database",
      url: "https://sqlty.kuncar.dev/",
    },
    fixable: "code",
    hasSuggestions: true,
    schema: [OPTIONS],
    messages: {
      sql: "{{message}} [{{rule}}]",
      missingTypeAnnotation: "Query is missing its row type: {{type}}",
      incorrectTypeAnnotation: "Row type does not match the query: expected {{type}}",
      apply: "Replace with `{{replacement}}`",
      annotate: "Annotate the row type {{type}}",
    },
  },
  create(context) {
    const options = context.options[0] ?? {};
    const { targets, ...settings } = settingsOf(options);
    const { sourceCode } = context;
    const kept = new Set(Object.values(options.overrides?.types ?? {}).flatMap((type) => type.match(/[A-Za-z_$][\w$]*/g) ?? []));
    const typed = !/\.[cm]?jsx?$/.test(context.filename);
    const judging = options.rules?.["param-type-mismatch"] !== "ignore";
    const targeted = (node) => {
      const name = tagName(node);
      return name && targets.find((target) => target.matches(name));
    };
    const fragment = (node) =>
      (node.type === "TaggedTemplateExpression" && targeted(node.tag)) || (node.type === "CallExpression" && targeted(node.callee));
    let schema;
    let project;
    let source;

    return {
      TaggedTemplateExpression(node) {
        const target = targeted(node.tag);
        if (!target || node.quasi.expressions.some(fragment)) return;
        if (!schema) {
          const found = projectOf(context.physicalFilename);
          project = found && {
            ...found,
            settings: { ...found.settings, ...(options.dialect && { dialect: options.dialect }), rules: { ...found.settings.rules, ...options.rules } },
          };
          schema = schemaOf(options, context.cwd, project);
        }
        const written = node.typeArguments ?? node.typeParameters;
        const template = {
          quasis: node.quasi.quasis.map((element) => ({ raw: element.value.raw, start: element.range[0] + 1 })),
          expressions: node.quasi.expressions.map((expression) => ({ start: expression.range[0], end: expression.range[1], members: judging && membersOf(expression, sourceCode) })),
          typeArguments: written && { start: written.range[0], end: written.range[1], inner: expand(written.params[0], sourceCode, (source ??= uncommented(sourceCode)), kept) },
          tag: { start: node.tag.range[0], end: node.tag.range[1] },
        };
        const found = check(template, {
          ...settings,
          dialect: settings.dialect ?? project?.settings.dialect,
          engine,
          schema,
          project: project?.settings,
          target: typed ? target : { ...target, skipTypeAnnotations: true },
        });
        if (found.error) throw new Error(`sqlty: ${found.error}`);
        for (const problem of found.problems) {
          const loc = { start: sourceCode.getLocFromIndex(problem.start), end: sourceCode.getLocFromIndex(problem.end) };
          const fixes = problem.fix.map((edit) => (fixer) => fixer.replaceTextRange([edit.start, edit.end], edit.replacement));
          if (problem.rule !== "row-type" || !found.type) {
            const suggest = problem.fix.map((edit, i) => ({ messageId: "apply", data: { replacement: edit.replacement }, fix: fixes[i] }));
            context.report({ loc, messageId: "sql", data: { message: problem.message, rule: problem.rule }, suggest });
            continue;
          }
          const data = { type: found.type };
          context.report({
            loc,
            messageId: problem.missing ? "missingTypeAnnotation" : "incorrectTypeAnnotation",
            data,
            ...(options.enforceType === "suggest" ? { suggest: [{ messageId: "annotate", data, fix: fixes[0] }] } : { fix: fixes[0] }),
          });
        }
      },
    };
  },
};

const plugin = {
  meta: { name: metadata.name, version: metadata.version },
  rules: { "check-sql": checkSql },
};

export default plugin;
