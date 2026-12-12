import assert from "node:assert/strict";
import { chmodSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import {
  compareVersions,
  completionNotice,
  findServer,
  highlighting,
  type Settings,
} from "../../server";

const settings: Settings = {
  path: [],
  interpreter: [],
  breaking: { against: "", direction: "both" },
  completion: { enable: true },
  highlighting: { enable: true },
  typescript: { targets: [{ tag: "sql" }] },
};

function script(name: string, output: string): string {
  const path = join(mkdtempSync(join(tmpdir(), "sqlty-server-")), name);
  writeFileSync(path, `#!/bin/sh\necho "${output} $*"\n`);
  chmodSync(path, 0o755);
  return path;
}

test("sqlty.path wins over the interpreter and PATH", async () => {
  const sqlty = script("sqlty", "sqlty 0.6.0");
  const found = await findServer({ ...settings, path: [sqlty] }, [script("python", "sqlty 9.0")]);
  assert.deepEqual(found, {
    server: { command: sqlty, args: ["server"], origin: "sqlty.path", version: "0.6.0" },
  });
});

test("the interpreter runs sqlty as a module", async () => {
  const python = script("python", "sqlty 0.6.0");
  const found = await findServer({ ...settings, path: ["~/missing", "~"] }, [python, "-I"]);
  assert.deepEqual(found, {
    server: {
      command: python,
      args: ["-I", "-m", "sqlty", "server"],
      origin: "interpreter",
      version: "0.6.0",
    },
  });
});

test("a sqlty too old is named, one that is not sqlty is skipped", async () => {
  const old = script("sqlty", "sqlty 0.2.9");
  const other = script("other", "other 1.0");
  const path = process.env.PATH;
  process.env.PATH = "";
  try {
    const found = await findServer({ ...settings, path: [other, old] }, []);
    assert.ok("error" in found);
    assert.match(
      found.error,
      /needs sqlty 0\.3\.0 or newer, found 0\.2\.9 \(.*sqlty, from sqlty\.path\)/,
    );
    assert.deepEqual(await findServer(settings, undefined), {
      error: "SQLTy: no sqlty found. Install sqlty in the selected interpreter, or set sqlty.path.",
    });
  } finally {
    process.env.PATH = path;
  }
});

test("versions compare by release, a pre-release as its release", () => {
  assert.equal(compareVersions("0.3.0", "0.3"), 0);
  assert.equal(compareVersions("0.3.0a1", "0.3.0"), 0);
  assert.equal(compareVersions("0.10.0", "0.9.9"), 1);
  assert.equal(compareVersions("0.2.0.dev2", "0.3.0"), -1);
  assert.equal(compareVersions("1.0.0.dev2", "0.99.0"), 1);
  assert.equal(compareVersions("dev", "0.0.0"), 0);
});

test("completion is noticed only when it is on and not advertised", () => {
  assert.equal(
    completionNotice(settings, false, "0.3.0"),
    "SQLTy: completion needs sqlty 0.4.0 or newer, found 0.3.0. " +
      "Upgrade it: `uv add --dev 'sqlty>=0.4.0'` or `pip install -U sqlty`, " +
      "or set sqlty.completion.enable to false.",
  );
  assert.equal(completionNotice(settings, true, "0.4.0"), undefined);
  assert.equal(
    completionNotice({ ...settings, completion: { enable: false } }, false, "0.3.0"),
    undefined,
  );
});

test("only a server that limits highlighting to .sql files gets it", () => {
  assert.deepEqual(highlighting(settings, "0.9.1"), { enable: true, languages: ["sql"] });
  assert.equal(highlighting(settings, "0.9.0").enable, false);
  assert.equal(
    highlighting({ ...settings, highlighting: { enable: false } }, "1.0.0").enable,
    false,
  );
});
