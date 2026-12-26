import fs from "node:fs";
import path from "node:path";
import { load } from "@sqlty/wasm";
import { check, OPTIONS, settingsOf } from "./core.js";
import metadata from "./package.json" with { type: "json" };

const engine = await load();
const drivers = new Map(engine({ op: "drivers", language: "typescript" }).drivers.map((driver) => [driver.name, driver]));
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
    : sqlFiles([project?.settings.schema ?? project?.settings.migrations ?? []].flat(), project?.base);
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

/** The name `targets` know the tag `node` by: a call such as `sql.type(schema)` is `sql.type()`. */
function targetName(node) {
  if (node.type !== "CallExpression") return tagName(node);
  const callee = tagName(node.callee);
  return callee && `${callee}()`;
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
function expandType(node, sourceCode, text, kept, seen = new Set()) {
  if (node.type === "TSQualifiedName") return undefined;
  if (node.type === "TSTypeReference" && !node.typeArguments && node.typeName.type === "Identifier" && !kept.has(node.typeName.name)) {
    const declared = declaration(node.typeName, sourceCode);
    if (declared === null) return undefined;
    if (declared && !seen.has(declared)) {
      const alias = declared.type === "TSTypeAliasDeclaration";
      const plain = declared.type === "TSInterfaceDeclaration" && !declared.extends?.length && !declared.typeParameters;
      if (!alias && !plain) return undefined;
      const body = alias ? declared.typeAnnotation : declared.body;
      const inner = expandType(body, sourceCode, text, kept, new Set(seen).add(declared));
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
    const inner = expandType(child, sourceCode, text, kept, seen);
    if (inner === undefined) return undefined;
    written += text.slice(at, child.range[0]) + inner;
    at = child.range[1];
  }
  return written + text.slice(at, node.range[1]);
}

/**
 * The values `node` may hold, each as the engine judges what the driver sends, by its TypeScript type;
 * `[]` without type information. A `const` bound to a literal is that literal.
 */
function membersOf(node, sourceCode) {
  const services = sourceCode.parserServices;
  if (!services?.program) return [];
  const checker = services.program.getTypeChecker();
  const bound = node.type === "Identifier" && constant(node, sourceCode);
  const init = bound && bound.node.id === bound.name ? bound.node.init : undefined;
  const literal = init && (init.type === "Literal" || (init.type === "UnaryExpression" && init.operator === "-" && init.argument.type === "Literal"));
  return valuesOf([checker.getTypeAtLocation(services.esTreeNodeToTSNodeMap.get(literal ? init : node))], checker);
}

/** The values of `types`. A member of no value the plugin knows, such as `string`, `any` or an object, is left out. */
function valuesOf(types, checker) {
  return types.flatMap((type) => (type.isUnion() ? type.types : [type])).flatMap((member) => {
    if (member.isStringLiteral()) return member.value.isWellFormed() ? [{ string: member.value }] : [];
    if (member.isNumberLiteral()) return [{ number: String(member.value) }];
    if (typeof member.value?.base10Value === "string") return [{ bigint: `${member.value.negative ? "-" : ""}${member.value.base10Value}` }];
    const name = checker.typeToString(member);
    if (name === "true" || name === "false") return [{ boolean: name === "true" }];
    if (name === "null" || name === "undefined") return [{ [name]: true }];
    return name === "Date" ? [{ date: true }] : [];
  });
}

/** The checker and the type of `node`; `undefined` without type information. */
function typeOf(node, sourceCode) {
  const services = sourceCode.parserServices;
  if (!services?.program) return undefined;
  const checker = services.program.getTypeChecker();
  return { checker, type: checker.getTypeAtLocation(services.esTreeNodeToTSNodeMap.get(node)) };
}

/** The values of the elements of the array or tuple `node` holds; `undefined` for another value or without type information. */
function elementsOf(node, sourceCode) {
  const found = typeOf(node, sourceCode);
  if (!found) return undefined;
  const { checker, type } = found;
  return checker.isArrayType(type) || checker.isTupleType(type) ? valuesOf(checker.getTypeArguments(type), checker) : undefined;
}

/** The names of the types `node` may hold; `[]` for `any`, `unknown`, a type parameter or without type information. */
function typeNames(node, sourceCode) {
  const found = typeOf(node, sourceCode);
  if (!found || found.type.isTypeParameter()) return [];
  const { checker, type } = found;
  const names = (type.isUnion() ? type.types : [type]).map((member) => (member.aliasSymbol ?? member.getSymbol())?.getName() ?? checker.typeToString(checker.getBaseTypeOfLiteralType(member)));
  return names.filter((name) => name !== "any" && name !== "unknown");
}

/** The one `const` declaration of the variable `name` refers to, if it is one. */
function constant(name, sourceCode) {
  for (let scope = sourceCode.getScope(name); scope; scope = scope.upper) {
    const defs = scope.set.get(name.name)?.defs;
    if (defs) return defs.length === 1 && defs[0].type === "Variable" && defs[0].parent.kind === "const" ? defs[0] : undefined;
  }
}

const MAX_VARIANTS = 16;

/** What the one `const` declaration of `name` binds it to. */
function constInit(name, sourceCode) {
  const bound = constant(name, sourceCode);
  return bound && bound.node.id === bound.name ? bound.node.init : undefined;
}

/**
 * The names of what `node` may call, tag or read, through `?:`, `??`, a cast, a `const` or a `const` arrow
 * function: `Prisma.join()` for `Prisma.join(ids)`, the tag of a template for a method called on it.
 */
function writtenNames(node, sourceCode, depth = 0) {
  if (depth > 8) return [];
  const names = (...nodes) => nodes.flatMap((inner) => writtenNames(inner, sourceCode, depth + 1));
  const init = node.type === "Identifier" ? constInit(node, sourceCode) : undefined;
  if (init) return names(init);
  if (node.type === "ConditionalExpression") return names(node.consequent, node.alternate);
  if (node.type === "LogicalExpression") return names(node.left, node.right);
  if (node.type.startsWith("TS") && node.expression) return names(node.expression);
  const called = node.type === "CallExpression" && node.callee.type === "Identifier" ? constInit(node.callee, sourceCode) : undefined;
  if (called?.type === "ArrowFunctionExpression") return names(called.body);
  const name = node.type === "TaggedTemplateExpression" ? targetName(node.tag) : (targetName(node) ?? chainedOn(node));
  return name ? [name] : [];
}

/** The tag of the template that `node` calls methods on: `db.raw.sql` for ``db.raw.sql`...`.returnsRow({})``. */
function chainedOn(node) {
  let object = node;
  while (object.type === "CallExpression" || object.type === "MemberExpression") object = object.callee ?? object.object;
  return object.type === "TaggedTemplateExpression" ? targetName(object.tag) : undefined;
}

/** What a string, a boolean or an object literal of them holds; `undefined` for another expression. */
function literal(node) {
  if (node.type === "Literal") return ["string", "boolean"].includes(typeof node.value) ? node.value : undefined;
  if (node.type !== "ObjectExpression" || !node.properties.every((property) => property.type === "Property" && !property.computed)) return undefined;
  const entries = node.properties.map((property) => [keyOf(property), literal(property.value)]);
  return entries.some(([, value]) => value === undefined) ? undefined : Object.fromEntries(entries);
}

function keyOf(property) {
  return property.key.name ?? String(property.key.value);
}

/** The method called on the template `node` and the `entries` of its object literal that no later spread replaces. */
function callOn(node) {
  const { parent } = node;
  if (parent.type !== "MemberExpression" || parent.computed || parent.parent.type !== "CallExpression" || parent.parent.callee !== parent) return undefined;
  const properties = parent.parent.arguments[0]?.properties ?? [];
  const written = properties.slice(properties.findLastIndex((property) => property.type === "SpreadElement") + 1).filter((property) => !property.computed);
  return {
    name: parent.property.name,
    entries: written.map(({ key, range, value }) => ({ key: keyOf({ key }), start: range[0], end: range[1], value_start: value.range[0], value_end: value.range[1], value: literal(value) })),
  };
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
      fix: "{{title}}",
    },
  },
  create(context) {
    const options = context.options[0] ?? {};
    const { targets, ...settings } = settingsOf(options);
    const { sourceCode } = context;
    const kept = new Set(Object.values(options.overrides?.types ?? {}).flatMap((type) => type.match(/[A-Za-z_$][\w$]*/g) ?? []));
    const typed = !/\.[cm]?jsx?$/.test(context.filename);
    const judging = options.rules?.["param-type-mismatch"] !== "ignore";
    const fragmentTags = drivers.get(options.driver)?.fragment_tags ?? [];
    const isFragment = (tag) => fragmentTags.some((name) => tagName(tag)?.endsWith(`.${name}`));
    const targeted = (node) => {
      const name = targetName(node);
      return name && targets.find((target) => target.matches(name));
    };
    const isTemplate = (node) => node?.type === "TaggedTemplateExpression" && (targeted(node.tag) || isFragment(node.tag));
    const isHelper = (node) => node.type === "CallExpression" && targeted(node.callee);
    const listed = (node) => (isHelper(node) && node.arguments.length === 1 ? elementsOf(node.arguments[0], sourceCode) : undefined);

    /**
     * The fragments `node` may be, each `{ tokens, choices }`: `{ text: true, raw, start }`
     * texts and value expressions, and the branch each `?:` test it went through took. `[node]`
     * alone for a value, `null` for a fragment whose SQL is not known.
     */
    const alternatives = (node, depth) => {
      if (depth > 8) return null;
      const value = [{ tokens: [node], choices: {} }];
      const spliceable = (found) => {
        const tokens = found?.flatMap((fragment) => fragment.tokens);
        if (tokens?.some((token) => token.text)) return found;
        return tokens?.some(isHelper) ? null : found && value;
      };
      if (isTemplate(node)) return expand(node, depth + 1);
      if (node.type === "ConditionalExpression") {
        const test = sourceCode.getText(node.test);
        const branch = (side, taken) =>
          alternatives(side, depth + 1)?.flatMap(({ tokens, choices }) => (choices[test] === !taken ? [] : [{ tokens, choices: { ...choices, [test]: taken } }]));
        const [yes, no] = [branch(node.consequent, true), branch(node.alternate, false)];
        return yes && no && spliceable([...yes, ...no]);
      }
      if (node.type === "Identifier") {
        const init = constInit(node, sourceCode);
        if (init) return spliceable(alternatives(init, depth + 1));
      }
      if (isHelper(node)) return listed(node) && value;
      if (node.type === "CallExpression") {
        const init = node.callee.type === "Identifier" ? constInit(node.callee, sourceCode) : undefined;
        if (init?.type === "ArrowFunctionExpression" && init.body.type !== "BlockStatement") return spliceable(alternatives(init.body, depth + 1));
      }
      return value;
    };

    /**
     * The texts and values of `template` with each fragment it interpolates spliced in, one
     * `{ tokens, choices }` per combination whose `?:` tests agree; `null` past `MAX_VARIANTS`
     * or for a fragment whose SQL is not known.
     */
    const expand = (template, depth) => {
      const { quasis, expressions } = template.quasi;
      const piece = (i) => ({ text: true, raw: quasis[i].value.raw, start: quasis[i].range[0] + 1 });
      let variants = [{ tokens: [piece(0)], choices: {} }];
      for (const [i, expression] of expressions.entries()) {
        const options = alternatives(expression, depth);
        if (!options || variants.length * options.length > MAX_VARIANTS) return null;
        variants = variants.flatMap((variant) =>
          options
            .filter(({ choices }) => Object.entries(choices).every(([test, taken]) => variant.choices[test] !== !taken))
            .map((option) => ({ tokens: [...variant.tokens, ...option.tokens, piece(i + 1)], choices: { ...variant.choices, ...option.choices } })),
        );
      }
      return variants;
    };

    /** Whether `node` is only ever spliced into another target template: directly, through `?:`, a `const` or a `const` arrow function. */
    const spliced = (node, seen = new Set()) => {
      const parent = node.parent;
      if (seen.has(parent)) return false;
      seen.add(parent);
      if (parent.type === "ConditionalExpression" && parent.test !== node) return spliced(parent, seen);
      if (parent.type === "TemplateLiteral") return isTemplate(parent.parent);
      if ((parent.type === "CallExpression" && parent.callee === node) || (parent.type === "ArrowFunctionExpression" && parent.body === node)) return spliced(parent, seen);
      if (parent.type !== "VariableDeclarator" || parent.init !== node || parent.id.type !== "Identifier" || parent.parent.kind !== "const") return false;
      const uses = sourceCode.getDeclaredVariables(parent)[0]?.references.filter((reference) => !reference.init) ?? [];
      return uses.length > 0 && uses.every(({ identifier }) => spliced(identifier, seen));
    };

    /** The template of `variant`, as `check` takes it: each run of texts one quasi's `pieces`. */
    const templateOf = (variant) => {
      const quasis = [{ pieces: [] }];
      const expressions = [];
      for (const token of variant.tokens) {
        if (token.text) {
          quasis.at(-1).pieces.push(token);
          continue;
        }
        const elements = listed(token);
        expressions.push({ start: token.range[0], end: token.range[1], members: judging ? (elements ?? membersOf(token, sourceCode)) : [], list: elements !== undefined, types: typeNames(token, sourceCode), names: writtenNames(token, sourceCode) });
        quasis.push({ pieces: [] });
      }
      return { quasis, expressions };
    };
    let schema;
    let project;
    let source;

    return {
      TaggedTemplateExpression(node) {
        const target = targeted(node.tag);
        if (!target || isFragment(node.tag) || spliced(node)) return;
        const variants = expand(node, 0);
        if (!variants) return;
        if (!schema) {
          const found = projectOf(context.physicalFilename);
          project = found && {
            ...found,
            settings: { ...found.settings, ...(options.dialect && { dialect: options.dialect }), ...(options.version && { version: options.version }), rules: { ...found.settings.rules, ...options.rules } },
          };
          schema = schemaOf(options, context.cwd, project);
        }
        const written = node.typeArguments ?? node.typeParameters;
        const shared = {
          typeArguments: written && { start: written.range[0], end: written.range[1], inner: expandType(written.params[0], sourceCode, (source ??= uncommented(sourceCode)), kept) },
          tag: { start: node.tag.range[0], end: node.tag.range[1], name: targetName(node.tag) },
          call: callOn(node),
        };
        const checkSettings = {
          ...settings,
          dialect: settings.dialect ?? project?.settings.dialect,
          engine,
          schema,
          project: project?.settings,
          target: typed ? target : { ...target, skipTypeAnnotations: true },
        };
        const found = check({ variants: variants.map(templateOf), ...shared }, checkSettings);
        if (found.error) throw new Error(`sqlty: ${found.error}`);
        for (const problem of found.problems) {
          const loc = { start: sourceCode.getLocFromIndex(problem.start), end: sourceCode.getLocFromIndex(problem.end) };
          const fixes = problem.fix.map((edit) => (fixer) => fixer.replaceTextRange([edit.start, edit.end], edit.replacement));
          const suggest = problem.fix.map((edit, i) => ({ messageId: "fix", data: { title: edit.title }, fix: fixes[i] }));
          context.report({ loc, messageId: "sql", data: { message: problem.message, rule: problem.rule }, ...(problem.autofix ? { fix: fixes[0] } : { suggest }) });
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
