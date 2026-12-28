// The docs in step with themselves and with the code they describe.
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { LUNCH_EXAMPLE, keptText, protectedText } from "../src/plan-model.ts";
import { DELETE_BLOCK } from "../src/proposal-model.ts";

const root = new URL("../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");
const escapeRegExp = (value: string) => value.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&");

test("the ADR index lists every ADR, and every row points at a file", () => {
  const files = readdirSync(new URL("docs/adr/", root)).filter(
    (f) => /^\d{4}-.+\.md$/.test(f) && !f.startsWith("0000"),
  );
  const index = read("docs/adr/README.md");
  const linked = [...index.matchAll(/^\| \[(\d{4})\]\((\d{4}-[^)]+\.md)\)/gm)];
  assert.deepEqual(
    linked.map((m) => m[2]),
    files.sort(),
  );
  for (const [, number, file] of linked) {
    assert.ok(file.startsWith(number), file);
    assert.ok(existsSync(new URL(`docs/adr/${file}`, root)), file);
  }
});

test("the SPEC names the exe, argument and registry key the app uses for the sprite", () => {
  const rust = read("app/src-tauri/src/sprite.rs");
  const constant = (name: string) => {
    const m = new RegExp(`const ${name}: &str = r?"([^"]+)";`).exec(rust);
    assert.ok(m, name);
    return m[1];
  };
  const spec = read("docs/SPEC.md");
  const section = spec.slice(
    spec.indexOf("### 桌面小精靈（F20）"),
    spec.indexOf("## 系統架構與技術選型"),
  );
  assert.ok(section.length > 0, "the F20 section is there");
  assert.ok(section.includes(constant("EXE_NAME")));
  assert.ok(section.includes(constant("WITH_POMODORO_ARG")));
  assert.ok(section.includes(`HKCU\\${constant("UNINSTALL_KEY")}`));
  assert.ok(section.includes("adr/0020-start-the-desktop-sprite.md"));
});

test("the SPEC states the shortest block's default and range the app uses", () => {
  const rust = read("app/src-tauri/src/plan_settings.rs");
  const def = rust.match(/fn default_min_block_min\(\) -> u32 \{\s*(\d+)\s*\}/)?.[1];
  const range = rust.match(/pub const MIN_BLOCK_MIN: \(u32, u32\) = \((\d+), (\d+)\);/);
  assert.ok(def && range, "default or range not found in plan_settings.rs");
  const spec = read("docs/SPEC.md");
  assert.ok(
    spec.includes(`每段至少，預設 ${def} 分鐘，可設 ${range[1]}–${range[2]}`),
    "SPEC 排程偏好 does not match plan_settings.rs",
  );
  assert.ok(read("CHANGELOG.md").includes(`預設 ${def} 分鐘`));
  assert.ok(spec.includes("ADR 0018"));
});

test("the SPEC states the event buffer's and the gap's defaults and ranges the app uses", () => {
  const rust = read("app/src-tauri/src/plan_settings.rs");
  const def = (field: string) => rust.match(new RegExp(`\\b${field}: (\\d+),`))?.[1];
  const range = (name: string) =>
    rust.match(new RegExp(`pub const ${name}: \\(u32, u32\\) = \\((\\d+), (\\d+)\\);`));
  const spec = read("docs/SPEC.md");
  const changelog = read("CHANGELOG.md");
  for (const [label, field, name] of [
    ["行程前後緩衝", "event_buffer_min", "EVENT_BUFFER_MIN"],
    ["讀書時段之間至少間隔", "gap_min", "GAP_MIN"],
  ]) {
    const d = def(field);
    const r = range(name);
    assert.ok(d && r, `${field} not found in plan_settings.rs`);
    assert.ok(
      spec.includes(`${label}，預設 ${d} 分鐘，可設 ${r[1]}–${r[2]}`),
      `SPEC 排程偏好 ${label} does not match plan_settings.rs`,
    );
  }
  const buffer = range("EVENT_BUFFER_MIN");
  assert.ok(
    changelog.includes(`預設 ${def("event_buffer_min")} 分鐘，可設 ${buffer?.[1]}–${buffer?.[2]}`),
  );
});

test("the SPEC states the protected time limits and the lunch example the app uses", () => {
  const rust = read("app/src-tauri/src/plan_settings.rs");
  const value = (name: string) => {
    const m = new RegExp(`pub const ${name}: \\w+ = (\\d+);`).exec(rust);
    assert.ok(m, name);
    return m[1];
  };
  const spec = read("docs/SPEC.md");
  assert.ok(spec.includes(`保留時間（選填，預設沒有，最多 ${value("MAX_PROTECTED")} 條）`));
  assert.ok(spec.includes(`名稱（可不填，最多 ${value("MAX_PROTECTED_NAME")} 字）`));
  assert.ok(spec.includes(`${value("MIN_KEEP_MIN")} 分鐘到範圍的長度`));
  assert.ok(spec.includes(`「${protectedText(LUNCH_EXAMPLE)}」`), "the lunch example");
  assert.ok(spec.includes("adr/0021-protected-time.md"));
  const changelog = read("CHANGELOG.md");
  assert.ok(changelog.includes(`最多 ${value("MAX_PROTECTED")} 條`));
  assert.ok(changelog.includes(`「每天 ${keptText(LUNCH_EXAMPLE)}」`), "the lunch example");
});

test("the SPEC quotes the question asked before a block is deleted", () => {
  const spec = read("docs/SPEC.md");
  assert.ok(spec.includes(`「${DELETE_BLOCK.title}${DELETE_BLOCK.text}」`));
  assert.ok(spec.includes("已經結束的時段只是紀錄，不能刪除"));
});

test("the licence is MIT everywhere it is stated", () => {
  const licence = read("LICENSE");
  assert.match(licence, /^MIT License\n\nCopyright \(c\) 2026 Study Assistant contributors\n/);
  assert.match(licence, /THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND/);
  for (const path of ["package.json", "app/package.json", "extension/package.json"]) {
    assert.equal(JSON.parse(read(path)).license, "MIT", path);
  }
  const lock = JSON.parse(read("package-lock.json")).packages;
  for (const key of ["", "app", "extension"])
    assert.equal(lock[key].license, "MIT", `lock "${key}"`);
  assert.match(read("app/src-tauri/Cargo.toml"), /^license = "MIT"$/m);
  assert.match(read("README.md"), /以 \[MIT 授權\]\(LICENSE\) 發布/);
  assert.doesNotMatch(read("README.md"), /尚未決定/);
});

test("the app's version is the same everywhere it is written, with its changelog section", () => {
  const version = JSON.parse(read("app/src-tauri/tauri.conf.json")).version as string;
  // Semantic versioning, with an optional pre-release such as -beta.1.
  assert.match(version, /^\d+\.\d+\.\d+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$/);
  for (const path of ["package.json", "app/package.json", "extension/package.json"]) {
    assert.equal(JSON.parse(read(path)).version, version, path);
  }
  const lock = JSON.parse(read("package-lock.json"));
  assert.equal(lock.version, version, "lock top level");
  for (const key of ["", "app", "extension"])
    assert.equal(lock.packages[key].version, version, `lock "${key}"`);
  const cargo = read("app/src-tauri/Cargo.toml");
  const pkg = cargo.slice(
    cargo.indexOf("[package]"),
    cargo.indexOf("\n[", cargo.indexOf("[package]")),
  );
  assert.match(pkg, new RegExp(`^version = "${escapeRegExp(version)}"$`, "m"));
  assert.match(
    read("app/src-tauri/Cargo.lock"),
    new RegExp(`name = "study-assistant"\\r?\\nversion = "${escapeRegExp(version)}"`),
  );
  const heading = `## [${version}]`;
  const changelog = read("CHANGELOG.md");
  assert.ok(changelog.includes(heading), heading);
  assert.ok(changelog.indexOf("## [Unreleased]") < changelog.indexOf(heading));
});

test("the SPEC states the relaxed conditions for a beta", () => {
  const version = JSON.parse(read("app/src-tauri/tauri.conf.json")).version as string;
  if (!version.includes("-beta")) return;
  const spec = read("docs/SPEC.md");
  const at = spec.indexOf(`測試版 ${version} 採用放寬的條件`);
  assert.ok(at > 0, "the beta paragraph names this version");
  const section = spec.slice(at, spec.indexOf("## 不在範圍內", at));
  for (const item of ["隱私說明", "解除安裝", "升級時保留資料", "Edge", "SHA-256", "SmartScreen"])
    assert.ok(section.includes(item), item);
});
