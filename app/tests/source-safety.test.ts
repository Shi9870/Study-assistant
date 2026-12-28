// No source file may hold a raw bidirectional control character: code that
// reads differently from how it runs ("Trojan Source"). Tests and code that
// need one write it as an escape.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { test } from "node:test";

const ROOTS = ["../src/", "../tests/", "../src-tauri/src/", "../../extension/src/", "../"];
const TEXT = /\.(ts|mjs|js|rs|json|html|css)$/;
const BIDI = /[\u{202A}-\u{202E}\u{2066}-\u{2069}]/u;

function files(dir: URL, deep: boolean): URL[] {
  return readdirSync(dir).flatMap((name) => {
    const url = new URL(name, dir);
    if (statSync(url).isDirectory()) return deep ? files(new URL(`${name}/`, dir), deep) : [];
    return TEXT.test(name) ? [url] : [];
  });
}

test("no raw bidirectional characters in the source", () => {
  const all = ROOTS.flatMap((r, i) =>
    // The app folder itself only for its own files (html, configs).
    files(new URL(r, import.meta.url), i < ROOTS.length - 1),
  );
  assert.ok(all.length > 50, `only ${all.length} files found`);
  const bad = all
    .filter((f) => BIDI.test(readFileSync(f, "utf8")))
    .map((f) => decodeURIComponent(f.pathname));
  assert.deepEqual(bad, []);
});
