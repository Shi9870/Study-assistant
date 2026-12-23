// The docs in step with themselves and with the code they describe.
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const read = (path: string) => readFileSync(new URL(path, root), "utf8");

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
