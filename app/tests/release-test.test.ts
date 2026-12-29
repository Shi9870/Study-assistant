// docs/發布前測試.md tells the maintainer what to look for after installing,
// upgrading and uninstalling. These checks keep its paths, names and
// on-screen text in step with the code and the installer configuration.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");
const doc = read("docs/發布前測試.md");
const conf = JSON.parse(read("app/src-tauri/tauri.conf.json"));

test("the check commands look where the installer and the app put things", () => {
  const product = conf.productName as string;
  const id = conf.identifier as string;
  assert.equal(conf.bundle.windows.nsis.installMode ?? "currentUser", "currentUser");
  // currentUser installs into %LOCALAPPDATA%\<productName>, registered under HKCU.
  const exe = /pub const SELF_EXE: &str = "([^"]+)";/.exec(read("app/src-tauri/src/services.rs"));
  assert.ok(exe);
  assert.ok(doc.includes(`"$env:LOCALAPPDATA\\${product}\\${exe[1]}"`));
  assert.ok(
    doc.includes(`"HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${product}"`),
  );
  assert.ok(doc.includes(`$id = "${id}"`));
  const chrome = /const CHROME_KEY: &str = r"([^"]+)";/.exec(
    read("app/src-tauri/src/browser_link.rs"),
  );
  assert.ok(chrome);
  assert.ok(doc.includes(`"HKCU:\\${chrome[1]}\\$id"`));
  assert.ok(doc.includes('"$env:APPDATA\\$id\\native-host.json"'));
  assert.ok(doc.includes('"$env:APPDATA\\$id\\study-assistant.db"'));
  const target = /Self::DiscordBot => "([^"]+)"/.exec(read("app/src-tauri/src/secrets.rs"));
  assert.ok(target);
  assert.ok(doc.includes(`Select-String "${target[1]}"`));
});

test("the build steps use the project's scripts and leave tauri.conf.json alone", () => {
  const scripts = JSON.parse(read("package.json")).scripts as Record<string, string>;
  assert.ok(scripts["build:installer"]);
  assert.ok(doc.includes("npm run build:installer"));
  // The older installer for the upgrade test overrides the version from a file.
  assert.ok(doc.includes('--config "$env:TEMP\\old-version.json"'));
  assert.match(doc, /'\{"version":"0\.1\.0-beta\.0"\}'/);
});

test("the on-screen text the steps quote is the text the app and installer show", () => {
  assert.ok(read("app/src/blocking.ts").includes("是系統程式或本程式，不能加入"));
  assert.ok(doc.includes("「是系統程式或本程式，不能加入」"));
  assert.ok(read("app/src/phone-ui.ts").includes('"金鑰已存在 Windows 認證管理員。"'));
  assert.ok(doc.includes("「金鑰已存在 Windows 認證管理員。」"));
  assert.ok(read("extension/public/blocked.html").includes(">提前結束這一輪…</button>"));
  assert.ok(doc.includes("「提前結束這一輪…」"));
  // The installer is English only (no NSIS languages set).
  assert.equal(conf.bundle.windows.nsis.languages, undefined);
  for (const text of [
    "Delete the application data",
    "Uninstall before installing",
    "Already Installed",
  ]) {
    assert.ok(doc.includes(`「${text}」`), text);
  }
});

test("the links into the install guide land on real headings", () => {
  const guide = read("docs/安裝與使用.md");
  assert.ok(doc.includes("](安裝與使用.md#在-chrome-或-edge-安裝擴充功能)"));
  assert.ok(guide.includes("\n### 在 Chrome 或 Edge 安裝擴充功能"));
  // SPEC's beta conditions point here.
  assert.ok(read("docs/SPEC.md").includes("[docs/發布前測試.md](發布前測試.md)"));
});
