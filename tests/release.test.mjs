import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, test } from "node:test";

import { entry, released, versions } from "../docs/assets/playground/release.js";

const REGISTRY = "https://registry.npmjs.org/@sqlty/wasm";
const TARBALL = `${REGISTRY}/-/wasm-1.2.3.tgz`;
const directory = mkdtempSync(join(tmpdir(), "sqlty-release-"));
const [packed] = JSON.parse(
  execFileSync("npm", ["pack", "--json", "--pack-destination", directory], {
    cwd: new URL("../npm/wasm/", import.meta.url),
  }),
);
const tarball = readFileSync(join(directory, packed.filename));
const wasm = readFileSync(new URL("../npm/wasm/sqlty_wasm.wasm", import.meta.url));
const integrity = `sha512-${createHash("sha512").update(tarball).digest("base64")}`;

const { fetch } = globalThis;
afterEach(() => (globalThis.fetch = fetch));

function registry(answers) {
  globalThis.fetch = async (url) => {
    const found = answers[url];
    if (found === undefined) return new Response("", { status: 404 });
    return new Response(found instanceof Uint8Array ? found : JSON.stringify(found));
  };
}

test("the releases, newest first, without placeholders, pre-releases and older JSON", async () => {
  const listed = ["0.0.0", "0.9.0", "0.10.0", "0.11.0", "0.12.0", "0.12.1-rc.1", "1.0.0"];
  registry({
    [REGISTRY]: {
      versions: Object.fromEntries(
        listed.map((version) => [version, { version, ...(version === "0.0.0" && { deprecated: "placeholder" }) }]),
      ),
    },
  });
  assert.deepEqual(await versions(), ["1.0.0", "0.12.0", "0.11.0"]);
});

test("a release is the module of its tarball", async () => {
  registry({ [`${REGISTRY}/1.2.3`]: { dist: { tarball: TARBALL, integrity } }, [TARBALL]: tarball });
  const { wasm: found, engine } = await released("1.2.3");
  assert.deepEqual(Buffer.from(found), wasm);
  assert.equal(engine, readFileSync(new URL("../npm/wasm/engine.js", import.meta.url), "utf8"));
});

test("a tarball the registry does not list is refused", async () => {
  registry({ [`${REGISTRY}/1.2.3`]: { dist: { tarball: TARBALL, integrity: "sha512-x" } }, [TARBALL]: tarball });
  await assert.rejects(released("1.2.3"), { message: "@sqlty/wasm@1.2.3 is not the published tarball" });
});

test("a missing release or tarball, or no version, is an error", async () => {
  registry({ [`${REGISTRY}/1.2.3`]: { dist: { tarball: TARBALL, integrity } } });
  await assert.rejects(released("1.2.3"), { message: `${TARBALL}: 404` });
  await assert.rejects(released("9.9.9"), { message: `${REGISTRY}/9.9.9: 404` });
  await assert.rejects(released("../latest"), { message: "../latest is not a release" });
  await assert.rejects(released("0.10.0"), { message: "0.10.0 answers in JSON older than 0.11.0" });
});

test("a file a tar archive lacks", () => {
  const tar = new Uint8Array(1024);
  tar.set(new TextEncoder().encode("package/other"), 0);
  tar.set(new TextEncoder().encode("0"), 124);
  tar.set(new TextEncoder().encode("package"), 345);
  assert.throws(() => entry(tar, "package/sqlty_wasm.wasm"), { message: "package/sqlty_wasm.wasm is not in the package" });
});
