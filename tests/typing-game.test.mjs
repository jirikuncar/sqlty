import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import { load as engine } from "../npm/wasm/engine.js";
import { load } from "../docs/assets/playground/go.js";
import { judge, source } from "../docs/typing-game/judge.js";
import { LEVELS, SLOT, STORIES } from "../docs/typing-game/levels.js";

const sqlty = await engine(await readFile(new URL("../npm/wasm/sqlty_wasm.wasm", import.meta.url)));
const wasm = await readFile(new URL("../docs/assets/playground/sqlty_go.wasm", import.meta.url));
const vet = await load(new Response(wasm, { headers: { "content-type": "application/wasm" } }));
const rules = (level, values) => judge(level, values, sqlty, vet).map(({ rule, message }) => `${rule}: ${message}`);

for (const [index, level] of LEVELS.entries()) {
  test(`level ${index + 1}, ${level.title}: sqlty accepts the answer and rejects a wrong one`, () => {
    assert.equal(level.code.split(SLOT).length - 1, level.answers.length);
    assert.deepEqual(rules(level, level.answers), [], source(level, level.answers));
    assert.notDeepEqual(rules(level, level.wrong ?? level.answers.map(() => "bytes")), []);
    assert.ok(STORIES[level.story]);
  });
}

test("an equivalent spelling of an answer is accepted too", () => {
  const sum = LEVELS.find(({ answers }) => answers[0] === "Decimal | None");
  assert.deepEqual(rules(sum, ["None | Decimal"]), []);
});
