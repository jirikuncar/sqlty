export const OPTIONS = {
  type: "object",
  properties: {
    schema: { anyOf: [{ type: "string" }, { type: "array", items: { type: "string" } }] },
    migrationsDir: { type: "string" },
    dialect: { type: "string" },
    version: { type: "string" },
    driver: { type: "string" },
    rules: { type: "object", additionalProperties: { enum: ["error", "warn", "ignore"] } },
    enforceType: { enum: ["fix", "suggest"] },
    overrides: {
      type: "object",
      properties: { types: { type: "object", additionalProperties: { type: "string" } } },
      additionalProperties: false,
    },
    targets: {
      type: "array",
      items: {
        type: "object",
        properties: {
          tag: { type: "string" },
          transform: { type: "string" },
          fieldTransform: { enum: ["camel", "pascal", "snake", "screaming snake"] },
          skipTypeAnnotations: { type: "boolean" },
        },
        required: ["tag"],
        additionalProperties: false,
      },
    },
  },
  additionalProperties: false,
};

/**
 * What `check` takes from the options of the `sqlty/check-sql` rule, all but the schema, and
 * its `targets`, each with `matches(name)` for a tag name such as `db.query`.
 */
export function settingsOf(options) {
  const rules = Object.entries(options.rules ?? {}).map(([rule, severity]) => `${JSON.stringify(rule)} = ${JSON.stringify(severity)}`);
  const version = options.version ? `version = ${JSON.stringify(options.version)}\n` : "";
  return {
    dialect: options.dialect,
    config: version + (rules.length ? `[rules]\n${rules.join("\n")}\n` : ""),
    driver: options.driver,
    enforce: options.enforceType,
    overrides: options.overrides?.types,
    targets: (options.targets ?? [{ tag: "sql" }]).map((target) => ({ ...target, matches: matcher(target.tag) })),
  };
}

function matcher(tag) {
  const regex = /^\/(.*)\/$/.exec(tag)?.[1];
  if (!regex) return (name) => name === tag;
  const compiled = new RegExp(`^(?:${regex})$`);
  return (name) => compiled.test(name);
}

/**
 * Check one template: `quasis` its texts as written, each with the source offset of its start,
 * or `pieces` of them where a fragment was spliced in, and `expressions` the source ranges of
 * its interpolations with the `members` their values may be, the names of their `types` and
 * the `name` of what they call; or `variants` of both, one per
 * combination of spliced fragments. `typeArguments` is the source range and `inner` text of
 * its `<...>` if written (`inner` undefined when it cannot be read, which leaves it unjudged),
 * `tag` the source range and `name` of its tag, and `call` the `name` of the method called on
 * it with the `entries` of its object literal.
 * `settings` has the engine, `schema` (`key` and `text()`), `dialect`, `config` (or `project`,
 * the `sqlty.toml` table the file reads, in its place), `driver`, `enforce`, `overrides` and
 * `target`.
 *
 * The answer has `problems`: offsets into the source, each with its `fix` edits, each edit
 * with a `title`, and `autofix` when the first edit applies without asking. `sql`, `columns`,
 * `params` and `type` are what the engine read; `error` says why it could not.
 */
export function check({ quasis, expressions, variants, typeArguments, tag, call }, settings) {
  const { engine, schema, target = {} } = settings;
  const request = {
    op: "query",
    schema_key: schema?.key,
    dialect: settings.dialect ?? "postgres",
    config: settings.config ?? "",
    typescript: { driver: settings.driver, types: settings.overrides },
    settings: settings.project,
    template: { quasis, expressions, variants, type_arguments: typeArguments, tag, call, target, enforce: settings.enforce },
  };
  let answer = engine(request);
  if (answer.need === "schema") {
    const text = schema.text();
    answer = engine(text.trim() ? { ...request, schema: text } : { ...request, schema_key: undefined });
  }
  return answer.error ? { error: answer.error, problems: [] } : answer;
}
