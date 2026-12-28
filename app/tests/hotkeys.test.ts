// Runs with Node's built-in test runner (`npm test`); no extra packages.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  type Status,
  keyName,
  keyNote,
  readCombo,
  windowHint,
  windowHotkey,
  windowKeys,
} from "../src/hotkeys-ui.ts";

type Mods = Partial<{
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
  repeat: boolean;
}>;
/** A press of the physical key `code`, which types `key`. */
const press = (code: string, key: string, extra: Mods = {}) => ({
  code,
  key,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  repeat: false,
  ...extra,
});

const status = (next: string, away: string, taken = false): Status => ({
  enabled: true,
  keys: [
    { key: "next", label: `Ctrl+Alt+${next}`, windowKey: next, taken },
    { key: "away", label: `Ctrl+Alt+${away}`, windowKey: away, taken: false },
  ],
});
const defaults = windowKeys(status("F", "A"));

test("physical keys are named the way the backend writes them", () => {
  assert.equal(keyName("KeyF"), "F");
  assert.equal(keyName("Digit5"), "5");
  assert.equal(keyName("F12"), "F12");
  assert.equal(keyName("F13"), null);
  assert.equal(keyName("Space"), null);
});

test("the main key alone acts in the main window", () => {
  assert.equal(windowHotkey(press("KeyF", "f"), false, false, defaults), "next");
  assert.equal(windowHotkey(press("KeyA", "A"), false, false, defaults), "away");
  assert.equal(windowHotkey(press("KeyR", "r"), false, false, defaults), null);
});

test("the main key follows the chosen combination", () => {
  const keys = windowKeys(status("J", "F5"));
  assert.equal(windowHotkey(press("KeyJ", "j"), false, false, keys), "next");
  assert.equal(windowHotkey(press("F5", "F5"), false, false, keys), "away");
  assert.equal(windowHotkey(press("KeyF", "f"), false, false, keys), null);
});

test("not while typing, with a dialog open, held down, or with a modifier", () => {
  assert.equal(windowHotkey(press("KeyF", "f"), true, false, defaults), null);
  assert.equal(windowHotkey(press("KeyF", "f"), false, true, defaults), null);
  assert.equal(windowHotkey(press("KeyF", "f", { repeat: true }), false, false, defaults), null);
  // Ctrl+Alt+F is the global key, handled by the backend.
  assert.equal(
    windowHotkey(press("KeyF", "f", { ctrlKey: true, altKey: true }), false, false, defaults),
    null,
  );
  assert.equal(windowHotkey(press("KeyA", "a", { metaKey: true }), false, false, defaults), null);
});

test("pressing a new combination waits for the main key, and Esc cancels", () => {
  assert.deepEqual(readCombo(press("ControlLeft", "Control", { ctrlKey: true })), { kind: "wait" });
  assert.deepEqual(readCombo(press("Escape", "Escape")), { kind: "cancel" });
  assert.deepEqual(readCombo(press("KeyJ", "j", { ctrlKey: true, altKey: true })), {
    kind: "combo",
    combo: "Ctrl+Alt+J",
  });
  assert.deepEqual(readCombo(press("F5", "F5", { altKey: true, shiftKey: true })), {
    kind: "combo",
    combo: "Alt+Shift+F5",
  });
  // Sent on so the backend can say why it is refused.
  assert.deepEqual(readCombo(press("KeyJ", "j", { metaKey: true })), {
    kind: "combo",
    combo: "Win+J",
  });
  assert.deepEqual(readCombo(press("Space", " ", { ctrlKey: true })), {
    kind: "combo",
    combo: "Ctrl+Space",
  });
});

test("a key held by another program is called out only while hotkeys are on", () => {
  const s = status("F", "A", true);
  assert.match(keyNote(s.keys[0], true), /已被其他程式使用/);
  assert.match(keyNote(s.keys[1], true), /^離開一下/);
  assert.match(keyNote(s.keys[0], false), /^下一步/);
});

test("the window hint names the current main keys", () => {
  assert.equal(windowHint(status("J", "A")), "主視窗在最前面時，直接按 J 或 A 也可以。");
});
