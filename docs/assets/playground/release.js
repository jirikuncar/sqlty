const REGISTRY = "https://registry.npmjs.org/@sqlty/wasm";
const RELEASE = /^\d+\.\d+\.\d+$/;
const FIRST = "0.11.0";
const older = (version) => version.localeCompare(FIRST, "en", { numeric: true }) < 0;

export async function versions() {
  const found = await json(REGISTRY, { headers: { Accept: "application/vnd.npm.install-v1+json" } });
  return Object.values(found.versions)
    .filter(({ version, deprecated }) => RELEASE.test(version) && !deprecated && !older(version))
    .map(({ version }) => version)
    .sort((a, b) => b.localeCompare(a, "en", { numeric: true }));
}

export async function released(version) {
  if (!RELEASE.test(version)) throw new Error(`${version} is not a release`);
  if (older(version)) throw new Error(`${version} answers in JSON older than ${FIRST}`);
  const { dist } = await json(`${REGISTRY}/${version}`);
  const response = await fetch(dist.tarball);
  if (!response.ok) throw new Error(`${dist.tarball}: ${response.status}`);
  const tarball = await response.arrayBuffer();
  const digest = await crypto.subtle.digest("SHA-512", tarball);
  if (`sha512-${base64(digest)}` !== dist.integrity) throw new Error(`@sqlty/wasm@${version} is not the published tarball`);
  const unzipped = new Blob([tarball]).stream().pipeThrough(new DecompressionStream("gzip"));
  const tar = new Uint8Array(await new Response(unzipped).arrayBuffer());
  return { wasm: entry(tar, "package/sqlty_wasm.wasm"), engine: new TextDecoder().decode(entry(tar, "package/engine.js")) };
}

export function entry(tar, name) {
  const field = (header, start, length) => new TextDecoder().decode(header.subarray(start, start + length)).replace(/\0.*$/s, "");
  for (let at = 0; at + 512 <= tar.length; ) {
    const header = tar.subarray(at, at + 512);
    const prefix = field(header, 345, 155);
    const path = (prefix ? `${prefix}/` : "") + field(header, 0, 100);
    const size = parseInt(field(header, 124, 12), 8);
    if (path === name) return tar.slice(at + 512, at + 512 + size);
    if (!path) break;
    at += 512 + Math.ceil(size / 512) * 512;
  }
  throw new Error(`${name} is not in the package`);
}

async function json(url, init) {
  const response = await fetch(url, init);
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  return response.json();
}

function base64(buffer) {
  return btoa(String.fromCharCode(...new Uint8Array(buffer)));
}
