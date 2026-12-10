// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { keyLines, windowHotkey } from "../src/hotkeys-ui.ts";

const press = (key: string, extra: Partial<{ ctrlKey: boolean; altKey: boolean; metaKey: boolean; repeat: boolean }> = {}) => ({
  key,
  ctrlKey: false,
  altKey: false,
  metaKey: false,
  repeat: false,
  ...extra,
});

test("F and A alone act in the main window", () => {
  assert.equal(windowHotkey(press("f"), false, false), "next");
  assert.equal(windowHotkey(press("F"), false, false), "next");
  assert.equal(windowHotkey(press("a"), false, false), "away");
  assert.equal(windowHotkey(press("r"), false, false), null);
});

test("not while typing, with a dialog open, held down, or with a modifier", () => {
  assert.equal(windowHotkey(press("f"), true, false), null);
  assert.equal(windowHotkey(press("f"), false, true), null);
  assert.equal(windowHotkey(press("f", { repeat: true }), false, false), null);
  // Ctrl+Alt+F is the global key, handled by the backend.
  assert.equal(windowHotkey(press("f", { ctrlKey: true, altKey: true }), false, false), null);
  assert.equal(windowHotkey(press("a", { metaKey: true }), false, false), null);
});

test("a key held by another program is called out only while hotkeys are on", () => {
  const keys = [
    { key: "next" as const, label: "Ctrl+Alt+F", taken: true },
    { key: "away" as const, label: "Ctrl+Alt+A", taken: false },
  ];
  const on = keyLines({ enabled: true, keys });
  assert.match(on[0], /^Ctrl\+Alt\+F　已被其他程式使用/);
  assert.match(on[1], /^Ctrl\+Alt\+A　離開一下/);
  assert.match(keyLines({ enabled: false, keys })[0], /^Ctrl\+Alt\+F　下一步/);
});
