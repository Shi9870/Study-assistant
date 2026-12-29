// The GitHub Actions workflows: pinned actions, and a release flow that only
// drafts, from a tag on main, with the files and notes the beta needs.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");
const dir = ".github/workflows/";
const workflows = readdirSync(new URL(dir, root)).filter((f) => f.endsWith(".yml"));
const release = read(`${dir}release.yml`);

test("every action in every workflow is pinned to a full commit SHA, with its version", () => {
  assert.ok(workflows.includes("release.yml"));
  for (const file of workflows) {
    for (const m of read(dir + file).matchAll(/^\s*-?\s*uses:\s*(\S+)(.*)$/gm)) {
      assert.match(m[1], /^[\w.-]+\/[\w./-]+@[0-9a-f]{40}$/, `${file}: ${m[1]}`);
      assert.match(m[2], /^ # v\d+(\.\d+)*$/, `${file}: ${m[1]} needs its version`);
    }
  }
});

test("the release runs only for a version tag, and may only write releases", () => {
  const on = /^on:\n([\s\S]*?)\n\S/m.exec(release);
  assert.ok(on);
  assert.equal(on[1].trim(), 'push:\n    tags: ["v*"]');
  assert.match(release, /^permissions:\n {2}contents: read\n/m);
  const jobPermissions = [...release.matchAll(/^ {4}permissions:\n((?: {6}.+\n)+)/gm)].map((m) =>
    m[1].replace(/ #.*$/gm, "").trim(),
  );
  assert.deepEqual(jobPermissions, ["contents: write"]);
  assert.match(release, /persist-credentials: false/);
});

test("the release is built from the tagged source only: the tag must match the version and be on main", () => {
  assert.match(release, /"v\$version" -cne \$env:GITHUB_REF_NAME/);
  assert.match(release, /git merge-base --is-ancestor \$env:GITHUB_SHA origin\/main/);
  assert.match(release, /fetch-depth: 0/);
  // No cache restored from other runs.
  assert.doesNotMatch(release, /rust-cache|^\s*cache:/m);
  // Untrusted values reach scripts through the environment, never as ${{ }} in a script.
  const expressions = [...release.matchAll(/\$\{\{\s*([^}]+?)\s*\}\}/g)].map((m) => m[1]);
  assert.deepEqual(expressions.sort(), ["github.ref", "github.token"]);
});

test("the release drafts a pre-release with the installer, the extension and their SHA-256", () => {
  assert.match(release, /npm run tauri -w app -- build --bundles nsis/);
  assert.match(release, /npm run ext:build/);
  for (const name of [
    "Study-Assistant_${env:VERSION}_x64-setup.exe",
    "Study-Assistant-extension_${env:VERSION}.zip",
    "Copy-Item app/src-tauri/THIRD-PARTY-NOTICES.txt release/",
    "SHA256SUMS.txt",
  ])
    assert.ok(release.includes(name), name);
  // The licence texts come from the tagged source, offline, and fail loudly.
  assert.match(
    release,
    /cargo-about generate --locked --offline --fail about\.hbs -o THIRD-PARTY-NOTICES\.txt/,
  );
  assert.match(release, /node \.\.\/\.\.\/scripts\/npm-notices\.mjs THIRD-PARTY-NOTICES\.txt/);
  // Built before the files are collected, after the app. cargo-about runs
  // offline but reads every crate in Cargo.lock, not only the Windows ones the
  // build fetched, so all of them are fetched first in the same step.
  const at = (s: string) => release.indexOf(s);
  assert.ok(at("build --bundles nsis") < at("cargo-about generate"));
  const step = release.slice(at("name: Third-party licence texts"), at("cargo-about generate"));
  assert.match(step, /\n {10}cargo fetch --locked\n/);
  assert.doesNotMatch(step, /cargo fetch[^\n]*--target/);
  assert.match(step, /if \(\$LASTEXITCODE -ne 0\) \{ throw "cargo fetch failed\." \}/);
  assert.ok(at("cargo-about generate") < at("name: Collect the files"));
  assert.match(release, /Get-FileHash \$_\.FullName -Algorithm SHA256/);
  assert.match(release, /gh release create \$env:GITHUB_REF_NAME @flags @files/);
  assert.match(release, /"--draft", "--verify-tag"/);
  assert.match(release, /if \(\$env:VERSION\.Contains\("-"\)\) \{ \$flags \+= "--prerelease" \}/);
  assert.match(release, /"--notes-file", "\.github\/release-notes\.md"/);
});

test("the release notes say what a beta tester has to know", () => {
  const notes = read(".github/release-notes.md");
  for (const item of [
    "沒有程式碼簽章",
    "SmartScreen",
    "沒有自動更新",
    "只從這個頁面下載",
    "SHA-256",
    "SHA256SUMS.txt",
    "Get-FileHash",
    "刪除應用程式資料",
  ])
    assert.ok(notes.includes(item), item);
  // The file names in the notes are the ones the workflow uploads.
  assert.ok(notes.includes("Study-Assistant_<版本>_x64-setup.exe"));
  assert.ok(notes.includes("Study-Assistant-extension_<版本>.zip"));
  assert.ok(notes.includes("THIRD-PARTY-NOTICES.txt"));
});
