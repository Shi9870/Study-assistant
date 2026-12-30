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

test("each row of the results table is complete and uses the agreed words", () => {
  const lines = doc.split(/\r?\n/);
  const head = lines.findIndex((l) => l.startsWith("| 日期 | 版本 |"));
  assert.ok(head > 0, "the results table");
  const columns = lines[head].split("|").length;
  const rows = lines.slice(head + 2).filter((l) => l.startsWith("|"));
  assert.ok(rows.length > 0, "at least one run");
  for (const row of rows) {
    const cells = row
      .split("|")
      .slice(1, -1)
      .map((c) => c.trim());
    assert.equal(row.split("|").length, columns, row);
    assert.match(cells[0], /^\d{4}-\d{2}-\d{2}$/, "date");
    assert.match(cells[1], /^\d+\.\d+\.\d+(-[\w.]+)?$/, "version");
    // From 全新安裝 to 正式檔案.
    for (const result of cells.slice(3, 11)) {
      assert.ok(["通過", "失敗", "待測"].includes(result), `${result} in ${row}`);
    }
  }
});

test("a version gets a release date only after it passed the tests on this list", () => {
  const lines = doc.split(/\r?\n/);
  const head = lines.findIndex((l) => l.startsWith("| 日期 | 版本 |"));
  const rows = lines
    .slice(head + 2)
    .filter((l) => l.startsWith("|"))
    .map((l) =>
      l
        .split("|")
        .slice(1, -1)
        .map((c) => c.trim()),
    );
  const headings = [...read("CHANGELOG.md").matchAll(/^## \[(\d[^\]]*)\] - (.+?)\r?$/gm)];
  assert.ok(headings.length > 0, "a version heading");
  for (const [, version, date] of headings) {
    if (date === "尚未發布") continue;
    assert.match(date, /^\d{4}-\d{2}-\d{2}$/, `${version} date`);
    // 正式檔案 is tested on the draft, which the tag builds after this date is set.
    const passed = rows.filter(
      (r) => r[1] === version && r[0] <= date && r.slice(3, 10).every((c) => c === "通過"),
    );
    assert.ok(passed.length > 0, `no passing test run of ${version} on or before ${date}`);
    // The released files themselves must not have failed.
    for (const r of rows.filter((r) => r[1] === version))
      assert.notEqual(r[10], "失敗", `the released files of ${version} failed`);
  }
});
