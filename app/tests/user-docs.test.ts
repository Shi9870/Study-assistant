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
const privacyLines = privacy.split(/\r?\n/);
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
    // The privacy note gives each one a heading or quotes it in the text.
    assert.ok(
      privacyLines.includes(`### ${label}`) || privacy.includes(`「${label}」`),
      `privacy: ${label}`,
    );
  }
  for (const doc of [guide, privacy]) {
    assert.ok(doc.includes("設定 → 隱私權限"));
    assert.ok(doc.includes("同意並啟用"));
  }
});

test("the privacy note puts the data where the app keeps it", () => {
  const identifier = JSON.parse(read("app/src-tauri/tauri.conf.json")).identifier as string;
  assert.ok(rust("lib.rs").includes(`dir.join("study-assistant.db")`));
  assert.ok(privacy.includes(`| \`%APPDATA%\\${identifier}\` |`));
  assert.ok(privacy.includes("`study-assistant.db`"));
  assert.ok(privacy.includes(`| \`%LOCALAPPDATA%\\${identifier}\` |`));
  // errors.log, and its size limit.
  const log = rust("error_log.rs");
  assert.match(log, /pub const FILE_NAME: &str = "errors\.log";/);
  assert.match(log, /pub const MAX_BYTES: u64 = 1024 \* 1024;/);
  assert.match(privacy, /`errors\.log` 是錯誤紀錄，最多 1 MB/);
  // The guide sends testers to the privacy note for the log's place.
  assert.ok(privacy.includes("## 資料存在哪裡"));
  assert.ok(guide.includes("](隱私說明.md#資料存在哪裡)"));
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
  assert.ok(privacy.includes("主程式預設不連網"));
  assert.ok(privacy.includes("連到 Discord 傳送私訊"));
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
  // `build` makes no installer; `build:installer` makes one for testing at home.
  const scripts = JSON.parse(read("package.json")).scripts as Record<string, string>;
  assert.match(scripts.build, /tauri build -w app -- --no-bundle$/);
  assert.match(scripts["build:installer"], /tauri build -w app -- --bundles nsis$/);
  // Tauri keeps NSIS inside the project, not in %LOCALAPPDATA%\tauri.
  const bundle = JSON.parse(read("app/src-tauri/tauri.conf.json")).bundle as {
    useLocalToolsDir?: boolean;
  };
  assert.equal(bundle.useLocalToolsDir, true);
  assert.ok(readme.includes("`app/src-tauri/target/.tauri/`"));
  assert.doesNotMatch(readme, /沒有設定能改/);
  assert.doesNotMatch(readme, /還沒有安裝檔/);
});

test("the documents quote the uninstaller's checkbox in the installer's language", () => {
  // No languages set: Tauri builds the installer and uninstaller in English.
  const nsis = JSON.parse(read("app/src-tauri/tauri.conf.json")).bundle.windows.nsis as {
    languages?: string[];
  };
  assert.equal(nsis.languages, undefined, "installer language changed: update both documents");
  for (const doc of [guide, privacy]) {
    assert.ok(doc.includes("「Delete the application data」"));
    assert.doesNotMatch(doc, /勾選「刪除應用程式資料」/);
    // The bot key goes with that checkbox (ADR 0022), not with every uninstall.
    assert.doesNotMatch(doc, /瀏覽器連線設定和 Discord 金鑰/);
  }
  // Upgrading by hand shows the old uninstaller: the checkbox must stay off.
  assert.ok(guide.includes("**不要勾選「Delete the application data」**"));
});
