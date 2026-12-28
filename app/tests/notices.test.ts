// Third-party licence texts for each release: cargo-about for the Rust
// crates (app/src-tauri/about.toml), scripts/npm-notices.mjs for the npm
// packages built into the frontend.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { licenceFiles, noticesText, shippedPackages } from "../../scripts/npm-notices.mjs";

const root = new URL("../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");

/** The strings of a TOML array `key = [ ... ]`, comments dropped. */
function tomlList(text: string, key: string): string[] {
  const m = new RegExp(`^${key} = \\[([\\s\\S]*?)\\]`, "m").exec(text);
  assert.ok(m, key);
  return [...m[1].replace(/#.*$/gm, "").matchAll(/"([^"]+)"/g)].map((s) => s[1]);
}

test("cargo-about accepts exactly the licences cargo-deny allows, for the same target", () => {
  const about = read("app/src-tauri/about.toml");
  const deny = read("app/src-tauri/deny.toml");
  assert.deepEqual(tomlList(about, "accepted"), tomlList(deny, "allow"));
  assert.deepEqual(tomlList(about, "targets"), tomlList(deny, "targets"));
  // Only what is built into the program.
  assert.match(about, /^ignore-build-dependencies = true$/m);
  assert.match(about, /^ignore-dev-dependencies = true$/m);
});

test("the notices template prints each licence's full text, unescaped", () => {
  const hbs = read("app/src-tauri/about.hbs");
  assert.match(hbs, /\{\{#each licenses\}\}[\s\S]*\{\{\{text\}\}\}[\s\S]*\{\{\/each\}\}/);
  assert.match(
    hbs,
    /\{\{#each used_by\}\}[\s\S]*\{\{\{crate\.name\}\}\} \{\{\{crate\.version\}\}\}/,
  );
  // A plain-text file: double braces would turn & and < into HTML entities.
  assert.doesNotMatch(
    hbs.replace(/\{\{[#/]\w+[^}]*\}\}|\{\{\{[^}]+\}\}\}|\{\{count\}\}/g, ""),
    /\{\{/,
  );
});

test("the npm packages in the notices are the ones built into the app, not the dev tools", () => {
  const lock = JSON.parse(read("package-lock.json"));
  const shipped = shippedPackages(lock);
  assert.deepEqual(
    shipped.map((p) => p.name),
    ["@tauri-apps/api"],
  );
  // Every one is a runtime dependency of a workspace.
  const runtime = new Set(
    ["app/package.json", "extension/package.json"].flatMap((f) =>
      Object.keys(JSON.parse(read(f)).dependencies ?? {}),
    ),
  );
  for (const p of shipped) assert.ok(runtime.has(p.name), p.name);
  // Dev-only and workspace entries stay out.
  const fake = {
    packages: {
      "": {},
      "node_modules/@study-assistant/app": { link: true },
      "node_modules/eslint": { version: "9.0.0", dev: true },
      "node_modules/@tauri-apps/cli-win32-x64-msvc": { version: "2.0.0", devOptional: true },
      "node_modules/a/node_modules/b": { version: "1.0.0", license: "MIT" },
    },
  };
  assert.deepEqual(shippedPackages(fake), [
    { path: "node_modules/a/node_modules/b", name: "b", version: "1.0.0", license: "MIT" },
  ]);
});

test("the npm notices carry each package's own licence files", () => {
  assert.deepEqual(licenceFiles(new URL("node_modules/@tauri-apps/api/", root)), [
    "LICENSE-APACHE-2.0",
    "LICENSE-MIT",
  ]);
  const text = noticesText();
  assert.match(text, /^@tauri-apps\/api \S+ \(Apache-2\.0 OR MIT\)$/m);
  const mit = read("node_modules/@tauri-apps/api/LICENSE-MIT").trimEnd();
  assert.ok(text.includes(mit));
  assert.ok(text.includes("LICENSE-APACHE-2.0:"));
});

test("setup.ps1 and the release workflow pin the same cargo-about", () => {
  const setup = read("scripts/setup.ps1");
  const release = read(".github/workflows/release.yml");
  const local = /-Name 'cargo-about' -Version '([^']+)'[\s\S]*?-Sha256 '([0-9a-f]{64})'/.exec(
    setup,
  );
  assert.ok(local, "cargo-about in setup.ps1");
  assert.ok(setup.includes(`cargo-about-${local[1]}-x86_64-pc-windows-msvc.tar.gz`));
  assert.ok(release.includes(`ABOUT_VERSION: ${local[1]}\n`));
  assert.ok(release.includes(`ABOUT_SHA256: ${local[2]}\n`));
});
