// The install guide and the privacy note for testers, kept in step with
// the code they describe: the consents, where data lives, what goes online.
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = new URL("../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");
const guide = read("docs/安裝與使用.md");
const privacy = read("docs/隱私說明.md");
const rust = (file: string) => read(`app/src-tauri/src/${file}`);

/** Every file under `dir` (relative to the repo) with one of `exts`. */
function files(dir: string, exts: string[]): string[] {
  const out: string[] = [];
  const walk = (abs: string, rel: string) => {
    for (const name of readdirSync(abs)) {
      const a = join(abs, name);
      const r = `${rel}/${name}`;
      if (statSync(a).isDirectory()) walk(a, r);
      else if (exts.some((e) => name.endsWith(e))) out.push(r);
    }
  };
  walk(fileURLToPath(new URL(dir, root)), dir);
  return out;
}

test("both documents name every consent switch the app shows", () => {
  const labels = [...read("app/src/privacy.ts").matchAll(/^ {4}label: "([^"]+)",$/gm)].map(
    (m) => m[1],
  );
  assert.equal(labels.length, 5);
  for (const label of labels) {
    assert.ok(guide.includes(`| ${label} |`), `guide: ${label}`);
    assert.ok(privacy.includes(`| ${label} |`), `privacy: ${label}`);
  }
  for (const doc of [guide, privacy]) {
    assert.ok(doc.includes("⚙ 設定 → 隱私權限"));
    assert.ok(doc.includes("同意並啟用"));
  }
});

test("the privacy note puts the data where the app keeps it", () => {
  const identifier = JSON.parse(read("app/src-tauri/tauri.conf.json")).identifier as string;
  assert.ok(rust("lib.rs").includes(`dir.join("study-assistant.db")`));
  assert.ok(privacy.includes(`%APPDATA%\\${identifier}\\study-assistant.db`));
  assert.ok(privacy.includes(`%LOCALAPPDATA%\\${identifier}`));
  // errors.log, and its size limit.
  const log = rust("error_log.rs");
  assert.match(log, /pub const FILE_NAME: &str = "errors\.log";/);
  assert.match(log, /pub const MAX_BYTES: u64 = 1024 \* 1024;/);
  assert.ok(privacy.includes("`errors.log`，最多 1 MB"));
  assert.ok(guide.includes(`%APPDATA%\\${identifier}\\errors.log`));
  // The bot key's name in Credential Manager.
  const target = /Self::DiscordBot => "([^"]+)"/.exec(rust("secrets.rs"));
  assert.ok(target);
  assert.ok(privacy.includes(`\`${target[1]}\``));
});

test("only the phone reminder goes online, and only to discord.com", () => {
  // Rust: the one HTTP client is used in discord.rs alone.
  const users = files("app/src-tauri/src", [".rs"]).filter(
    (f) => !f.endsWith("_tests.rs") && /\bureq::/.test(read(f)),
  );
  assert.deepEqual(users, ["app/src-tauri/src/discord.rs"]);
  assert.match(rust("discord.rs"), /const API: &str = "https:\/\/discord\.com\/api\/v10";/);
  // The windows and the extension make no requests of their own.
  for (const f of [...files("app/src", [".ts"]), ...files("extension/src", [".ts"])]) {
    assert.doesNotMatch(
      read(f),
      /\bfetch\(|XMLHttpRequest|new WebSocket|EventSource|sendBeacon/,
      f,
    );
  }
  // The windows may only talk to the app itself.
  const csp = JSON.parse(read("app/src-tauri/tauri.conf.json")).app.security.csp as string;
  assert.match(csp, /connect-src ipc: http:\/\/ipc\.localhost;/);
  assert.ok(privacy.includes("`discord.com`"));
  assert.ok(privacy.includes("程式預設完全不連網"));
});

test("README, the release notes and the build script point testers the right way", () => {
  const readme = read("README.md");
  for (const doc of ["docs/安裝與使用.md", "docs/隱私說明.md"]) {
    assert.ok(existsSync(new URL(doc, root)), doc);
    assert.ok(readme.includes(`](${doc})`), `README links ${doc}`);
  }
  const notes = read(".github/release-notes.md");
  assert.ok(notes.includes("/blob/main/docs/安裝與使用.md)"));
  assert.ok(notes.includes("/blob/main/docs/隱私說明.md)"));
  // Installers are built only in GitHub Actions.
  const build = JSON.parse(read("package.json")).scripts.build as string;
  assert.match(build, /tauri build -w app -- --no-bundle$/);
  assert.doesNotMatch(readme, /安裝檔在 app\/src-tauri\/target\/release\/bundle/);
  assert.doesNotMatch(readme, /還沒有安裝檔/);
});
