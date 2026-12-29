// The app's named pipes (the extension's link and the plugins' channel) are
// all made in one place, which opens them to the user running the app only.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

const dir = new URL("../src-tauri/src/", import.meta.url);
const sources = readdirSync(dir)
  .filter((f) => f.endsWith(".rs"))
  .map((f) => ({ file: f, text: readFileSync(new URL(f, dir), "utf8") }));

test("only native::pipes creates a named pipe", () => {
  const makers = sources.filter((s) => s.text.includes("CreateNamedPipeW("));
  assert.deepEqual(
    makers.map((s) => s.file),
    ["native.rs"],
  );
  const native = makers[0].text;
  assert.equal(native.split("CreateNamedPipeW(").length, 2, "one call");
  // The call passes the owner-only access list, never the default one.
  assert.ok(native.includes('pub const OWNER_ONLY: &str = "D:P(A;;GA;;;OW)";'));
  assert.ok(native.includes("&HSTRING::from(OWNER_ONLY)"));
  assert.ok(native.includes("Some(&attrs),"));
});

test("both links take their pipes from native::pipes", () => {
  const text = (file: string) => sources.find((s) => s.file === file)?.text ?? "";
  assert.ok(text("native.rs").includes("super::pipes::accept(&pipe_name(), first,"));
  assert.ok(text("observe.rs").includes("crate::native::pipes::accept(name, first,"));
});
